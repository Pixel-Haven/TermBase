//! Multi-hop ProxyJump chains, proxy traversal, AWS SSM Session Manager, and `kubectl exec`
//! cloud transport adapters (M2 + M5 cloud transports).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::{JumpHop, Result, TermBaseError};

/// Maximum supported jump hops to prevent circular bastion chains.
pub const MAX_JUMP_HOPS: usize = 8;

/// Validates a jump chain length and hop endpoints.
pub fn validate_jump_chain(hops: &[JumpHop]) -> Result<()> {
    if hops.len() > MAX_JUMP_HOPS {
        return Err(TermBaseError::invalid_input(
            "jump chain exceeds maximum supported hop count",
        ));
    }
    for hop in hops {
        if hop.hostname.trim().is_empty() || hop.port == 0 {
            return Err(TermBaseError::invalid_input(
                "every jump hop requires a non-empty hostname and non-zero port",
            ));
        }
    }
    Ok(())
}

/// Interactive AWS Systems Manager (SSM) Session Manager target descriptor (zero open port 22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsSsmTarget {
    /// EC2 instance ID (`i-...`) or managed node ID (`mi-...`).
    pub target_id: String,
    /// Optional AWS CLI profile name.
    pub profile: Option<String>,
    /// Optional AWS region (e.g. `ap-southeast-1`).
    pub region: Option<String>,
}

/// Builds validated argv for launching an interactive AWS SSM session without shell interpolation.
pub fn build_aws_ssm_argv(target: &AwsSsmTarget) -> Result<Vec<String>> {
    let tid = target.target_id.trim();
    if !(tid.starts_with("i-") || tid.starts_with("mi-")) {
        return Err(TermBaseError::invalid_input(
            "AWS SSM target_id must start with i- or mi-",
        ));
    }
    let mut argv = vec![
        "aws".to_owned(),
        "ssm".to_owned(),
        "start-session".to_owned(),
        "--target".to_owned(),
        tid.to_owned(),
    ];
    if let Some(profile) = target.profile.as_deref().filter(|s| !s.trim().is_empty()) {
        argv.push("--profile".to_owned());
        argv.push(profile.trim().to_owned());
    }
    if let Some(region) = target.region.as_deref().filter(|s| !s.trim().is_empty()) {
        argv.push("--region".to_owned());
        argv.push(region.trim().to_owned());
    }
    Ok(argv)
}

/// Interactive Kubernetes `kubectl exec` pod/container target descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KubectlExecTarget {
    /// Optional kubeconfig context name.
    pub context: Option<String>,
    /// Kubernetes namespace.
    pub namespace: String,
    /// Target pod name.
    pub pod: String,
    /// Optional container name.
    pub container: Option<String>,
    /// Shell executable inside the container (defaults to `/bin/sh`).
    pub shell: String,
}

/// Builds validated argv for interactive `kubectl exec -it` without shell interpolation.
pub fn build_kubectl_exec_argv(target: &KubectlExecTarget) -> Result<Vec<String>> {
    if target.namespace.trim().is_empty() || target.pod.trim().is_empty() {
        return Err(TermBaseError::invalid_input(
            "kubectl exec requires non-empty namespace and pod",
        ));
    }
    let mut argv = vec!["kubectl".to_owned()];
    if let Some(ctx) = target.context.as_deref().filter(|s| !s.trim().is_empty()) {
        argv.push("--context".to_owned());
        argv.push(ctx.trim().to_owned());
    }
    argv.push("-n".to_owned());
    argv.push(target.namespace.trim().to_owned());
    argv.push("exec".to_owned());
    argv.push("-it".to_owned());
    argv.push(target.pod.trim().to_owned());
    if let Some(c) = target.container.as_deref().filter(|s| !s.trim().is_empty()) {
        argv.push("-c".to_owned());
        argv.push(c.trim().to_owned());
    }
    argv.push("--".to_owned());
    let shell = if target.shell.trim().is_empty() {
        "/bin/sh"
    } else {
        target.shell.trim()
    };
    argv.push(shell.to_owned());
    Ok(argv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_validated_aws_ssm_and_kubectl_exec_argvs() {
        let ssm = build_aws_ssm_argv(&AwsSsmTarget {
            target_id: "i-0a9f24bc81e04".to_owned(),
            profile: Some("prod".to_owned()),
            region: Some("ap-southeast-1".to_owned()),
        })
        .unwrap();
        assert_eq!(ssm[0], "aws");
        assert!(ssm.contains(&"i-0a9f24bc81e04".to_owned()));

        let k8s = build_kubectl_exec_argv(&KubectlExecTarget {
            context: Some("staging-sg".to_owned()),
            namespace: "platform".to_owned(),
            pod: "worker-7c9d4".to_owned(),
            container: Some("app".to_owned()),
            shell: "/bin/bash".to_owned(),
        })
        .unwrap();
        assert_eq!(k8s[0], "kubectl");
        assert!(k8s.ends_with(&["--".to_owned(), "/bin/bash".to_owned()]));
    }
}
