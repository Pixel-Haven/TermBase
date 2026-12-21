//! Production Safe Mode destructive command parser and challenge verdicts.
//!
//! Evaluates typed commands, multi-line bracketed pastes, snippets, and MultiExec
//! broadcasts **before bytes hit the remote PTY**.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use regex::Regex;
use serde::{Deserialize, Serialize};
use tb_core::{EnvironmentTier, Result, SafeModeLevel, TermBaseError};

/// Risk classification assigned to a shell command before transmission to a remote PTY.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    /// Read-only diagnostic command.
    ReadOnly,
    /// State-mutating but non-destructive command.
    Mutating,
    /// High-risk destructive command requiring confirmation on protected hosts.
    Destructive,
}

/// Interactive confirmation challenge emitted to the native UI shell when Safe Mode triggers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafeModeChallenge {
    /// Human-readable name of the matched rule.
    pub rule_name: String,
    /// Exact intercepted command text.
    pub command: String,
    /// Target host environment classification.
    pub environment: EnvironmentTier,
    /// Guard level active on the target host.
    pub level: SafeModeLevel,
    /// Whether OS biometric authentication (Touch ID / Face ID / Windows Hello / Polkit) is required.
    pub requires_biometric: bool,
}

/// Evaluation verdict emitted by [`SafeModeGuard::evaluate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SafeModeVerdict {
    /// Safe to transmit immediately to the remote PTY.
    Allow {
        /// Assessed command risk classification.
        risk: RiskLevel,
    },
    /// Intercepted; caller must hold newline dispatch until explicitly approved.
    Challenge(SafeModeChallenge),
}

struct CompiledRule {
    name: String,
    regex: Regex,
    risk: RiskLevel,
}

/// Built-in and custom-regex Production Safe Mode evaluator.
pub struct SafeModeGuard {
    rules: Vec<CompiledRule>,
}

const BUILTIN_RULES: [(&str, &str, RiskLevel); 16] = [
    (
        "Recursive Force Delete",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?rm\s+[^\n]*(-[a-zA-Z]*r[a-zA-Z]*f|-[a-zA-Z]*f[a-zA-Z]*r|--recursive\b[^\n]*--force|--force\b[^\n]*--recursive|--no-preserve-root)",
        RiskLevel::Destructive,
    ),
    (
        "Filesystem Format (mkfs)",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?mkfs(\.[a-z0-9]+)?\b",
        RiskLevel::Destructive,
    ),
    (
        "Raw Block Device Overwrite (dd)",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?dd\b[^\n]*of=/dev/",
        RiskLevel::Destructive,
    ),
    (
        "Disk Wipe or Partition Edit",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?(wipefs|fdisk|parted|sgdisk)\b",
        RiskLevel::Destructive,
    ),
    (
        "Host Power State Change",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?(shutdown|reboot|halt|poweroff|init\s+[06])\b",
        RiskLevel::Destructive,
    ),
    (
        "World-Writable Recursive chmod 777",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?chmod\s+[^\n]*-R[^\n]*777",
        RiskLevel::Destructive,
    ),
    (
        "Recursive Ownership Change (chown -R)",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?chown\s+[^\n]*-R\b",
        RiskLevel::Destructive,
    ),
    (
        "Shell Fork Bomb",
        r":\(\)\s*\{\s*:\s*\|\s*:\s*&\s*\}\s*;\s*:",
        RiskLevel::Destructive,
    ),
    (
        "Firewall Flush (iptables -F)",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?(iptables|ip6tables|nft)\s+[^\n]*(-F|--flush|flush\s+ruleset)",
        RiskLevel::Destructive,
    ),
    (
        "Kubernetes Resource Delete",
        r"(?i)(^|[;&|(\s])kubectl\s+[^\n]*delete\b",
        RiskLevel::Destructive,
    ),
    (
        "Helm Release Uninstall",
        r"(?i)(^|[;&|(\s])helm\s+[^\n]*(uninstall|delete)\b",
        RiskLevel::Destructive,
    ),
    (
        "Terraform Infrastructure Destroy",
        r"(?i)(^|[;&|(\s])(terraform|tofu)\s+[^\n]*destroy\b",
        RiskLevel::Destructive,
    ),
    (
        "SQL Destructive DDL/Truncate",
        r"(?i)\b(DROP\s+(DATABASE|SCHEMA|TABLE)|TRUNCATE\s+TABLE)\b",
        RiskLevel::Destructive,
    ),
    (
        "Critical Service Stop/Disable",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?systemctl\s+(stop|disable|mask)\b",
        RiskLevel::Destructive,
    ),
    (
        "Redis Destructive Flush",
        r"(?i)\b(FLUSHALL|FLUSHDB)\b",
        RiskLevel::Destructive,
    ),
    (
        "State-Mutating Command",
        r"(?i)(^|[;&|(\s])(sudo\s+|doas\s+)?(mv|cp|rm|chmod|chown|apt|yum|dnf|apk|systemctl\s+restart|kubectl\s+(apply|rollout|scale))\b",
        RiskLevel::Mutating,
    ),
];

impl SafeModeGuard {
    /// Compiles the built-in Production Safe Mode rule engine.
    pub fn builtin() -> Result<Self> {
        Self::with_custom_rules(&[])
    }

    /// Compiles built-in rules plus operator/org custom regex rules `(rule_name, regex_pattern)`.
    pub fn with_custom_rules(custom: &[(String, String)]) -> Result<Self> {
        let mut rules = Vec::with_capacity(BUILTIN_RULES.len() + custom.len());
        for (name, pattern, risk) in BUILTIN_RULES {
            let regex = Regex::new(pattern).map_err(|e| {
                TermBaseError::invalid_input(format!("invalid builtin safemode regex {name}: {e}"))
            })?;
            rules.push(CompiledRule {
                name: name.to_owned(),
                regex,
                risk,
            });
        }
        for (name, pattern) in custom {
            let regex = Regex::new(pattern).map_err(|e| {
                TermBaseError::invalid_input(format!("invalid custom safemode regex {name}: {e}"))
            })?;
            rules.push(CompiledRule {
                name: name.clone(),
                regex,
                risk: RiskLevel::Destructive,
            });
        }
        Ok(Self { rules })
    }

    /// Classifies command risk independently of host Safe Mode settings (used by AI Composer & MCP).
    pub fn classify_risk(&self, command: &str) -> (RiskLevel, Option<&str>) {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return (RiskLevel::ReadOnly, None);
        }
        for rule in &self.rules {
            if rule.risk == RiskLevel::Destructive && rule.regex.is_match(trimmed) {
                return (RiskLevel::Destructive, Some(rule.name.as_str()));
            }
        }
        for rule in &self.rules {
            if rule.risk == RiskLevel::Mutating && rule.regex.is_match(trimmed) {
                return (RiskLevel::Mutating, Some(rule.name.as_str()));
            }
        }
        (RiskLevel::ReadOnly, None)
    }

    /// Evaluates a candidate command against target host `environment`, `level`, and `biometric_policy`.
    pub fn evaluate(
        &self,
        command: &str,
        environment: EnvironmentTier,
        level: SafeModeLevel,
        biometric_policy: bool,
    ) -> SafeModeVerdict {
        let (risk, matched_rule) = self.classify_risk(command);
        if level == SafeModeLevel::Off || risk != RiskLevel::Destructive {
            return SafeModeVerdict::Allow { risk };
        }
        SafeModeVerdict::Challenge(SafeModeChallenge {
            rule_name: matched_rule.unwrap_or("Destructive Command").to_owned(),
            command: command.trim().to_owned(),
            environment,
            level,
            requires_biometric: level == SafeModeLevel::Guarded && biometric_policy,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intercepts_destructive_commands_on_production_and_staging() {
        let guard = SafeModeGuard::builtin().unwrap();

        let verdict = guard.evaluate(
            "sudo rm -rf /var/lib/postgresql/data/*",
            EnvironmentTier::Production,
            SafeModeLevel::Guarded,
            true,
        );
        match verdict {
            SafeModeVerdict::Challenge(ch) => {
                assert_eq!(ch.rule_name, "Recursive Force Delete");
                assert!(ch.requires_biometric);
            }
            SafeModeVerdict::Allow { .. } => panic!("expected SafeMode challenge"),
        }

        let k8s = guard.evaluate(
            "kubectl -n prod delete deployment api",
            EnvironmentTier::Staging,
            SafeModeLevel::Alert,
            true,
        );
        assert!(matches!(k8s, SafeModeVerdict::Challenge(c) if !c.requires_biometric));

        let safe = guard.evaluate(
            "df -h /srv && uptime",
            EnvironmentTier::Production,
            SafeModeLevel::Guarded,
            true,
        );
        assert_eq!(
            safe,
            SafeModeVerdict::Allow {
                risk: RiskLevel::ReadOnly
            }
        );
    }

    #[test]
    fn custom_regex_rules_intercept_org_specific_commands() {
        let guard = SafeModeGuard::with_custom_rules(&[(
            "Custom Cluster Wipe".to_owned(),
            r"acme-cli\s+nuke".to_owned(),
        )])
        .unwrap();
        let v = guard.evaluate(
            "acme-cli nuke --force",
            EnvironmentTier::Production,
            SafeModeLevel::Guarded,
            false,
        );
        assert!(matches!(v, SafeModeVerdict::Challenge(c) if c.rule_name == "Custom Cluster Wipe"));
    }
}
