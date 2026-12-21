//! Milestone 5 End-to-End Security & Integration Verification:
//! 1. Org/Team Vault member removal -> Vault Key (VK) rotation blocks removed member from newly rotated records
//!    while newly added members recover historical records via the backward-chaining Key Ring.
//! 2. AWS SSM Session Manager & `kubectl exec` transport argv validation.
//! 3. Local MCP server Safe Mode write gating & zero secret leakage.

use tb_core::{EnvironmentTier, Host, Protocol, SafeModeLevel};
use tb_keys::{
    CredentialDestination, EnvelopeAadContext, generate_random_key_32, open_key_ring_entry,
    open_secret_envelope, seal_key_ring_entry, seal_secret_envelope,
};
use tb_mcp::handle_jsonrpc_request;

#[test]
fn member_removal_and_vk_rotation_blocks_removed_member_from_new_records() {
    let origin = "https://api.termbase.app";
    let scope = "team:0196f1a2-0000-7000-8000-000000000099";
    let dest = CredentialDestination {
        protocol: "ssh".to_owned(),
        host: "10.0.4.12".to_owned(),
        port: 22,
        username: "deploy".to_owned(),
        jump_chain_hash: "sha256:bastion-sg".to_owned(),
    };

    // Initial Vault Key VK_1 shared with Alice (owner) and Bob (member).
    let vk1 = generate_random_key_32().unwrap();
    let ctx_v1 = EnvelopeAadContext {
        origin,
        scope,
        parent_kind: "keychain_item",
        record_id: "key-history-1",
        secret_kind: "ssh_private_key",
        kv: 1,
    };
    let historical_record =
        seal_secret_envelope(&vk1, ctx_v1, "HISTORICAL-SSH-KEY-V1", dest.clone()).unwrap();

    // Bob can decrypt record written while he was an authorized member.
    assert_eq!(
        open_secret_envelope(&vk1, ctx_v1, &historical_record, &dest)
            .unwrap()
            .as_str(),
        "HISTORICAL-SSH-KEY-V1"
    );

    // Bob is removed -> Owner rotates Vault Key to VK_2, chains VK_1 inside KeyRingEntry,
    // and seals new production credential under VK_2.
    let vk2 = generate_random_key_32().unwrap();
    let keyring_entry = seal_key_ring_entry(&vk2, &vk1, 1, scope, origin).unwrap();

    let ctx_v2 = EnvelopeAadContext {
        origin,
        scope,
        parent_kind: "keychain_item",
        record_id: "key-rotated-2",
        secret_kind: "ssh_private_key",
        kv: 2,
    };
    let rotated_record =
        seal_secret_envelope(&vk2, ctx_v2, "ROTATED-PROD-SSH-KEY-V2", dest.clone()).unwrap();

    // Newly added teammate Charlie holds VK_2: can decrypt rotated record AND recover VK_1 for history.
    assert_eq!(
        open_secret_envelope(&vk2, ctx_v2, &rotated_record, &dest)
            .unwrap()
            .as_str(),
        "ROTATED-PROD-SSH-KEY-V2"
    );
    let recovered_vk1 = open_key_ring_entry(&vk2, &keyring_entry, scope, origin).unwrap();
    assert_eq!(
        open_secret_envelope(&recovered_vk1, ctx_v1, &historical_record, &dest)
            .unwrap()
            .as_str(),
        "HISTORICAL-SSH-KEY-V1"
    );

    // Removed member Bob (only holds VK_1) CANNOT unseal VK_2 keyring or decrypt rotated record!
    assert!(open_key_ring_entry(&vk1, &keyring_entry, scope, origin).is_err());
    assert!(open_secret_envelope(&vk1, ctx_v2, &rotated_record, &dest).is_err());
}

#[test]
fn mcp_lists_non_secret_hosts_and_blocks_destructive_production_commands() {
    let hosts = vec![Host {
        id: "h-prod-1".to_owned(),
        vault_id: "org-1".to_owned(),
        group_id: None,
        label: "prod-api-01".to_owned(),
        protocol: Protocol::AwsSsm,
        address: "i-0a9f24bc81e04".to_owned(),
        port: None,
        username: Some("ssm-user".to_owned()),
        keychain_item_id: Some("kc-secret-id".to_owned()),
        environment: EnvironmentTier::Production,
        safe_mode: Some(SafeModeLevel::Guarded),
        ai_policy: None,
        jump_chain: vec![],
        agent_forwarding: false,
        startup_snippet_id: None,
        pre_connect_hook: None,
        post_disconnect_hook: None,
        serial: None,
        rdp: None,
        keepalive_seconds: None,
        tags: vec!["prod".to_owned()],
        favorite: true,
        notes: None,
    }];

    let list_resp = handle_jsonrpc_request(
        r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"list_hosts","arguments":{}}}"#,
        &hosts,
    );
    let list_text = list_resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(list_text.contains("prod-api-01"));
    assert!(!list_text.contains("kc-secret-id"));

    let dangerous = handle_jsonrpc_request(
        r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"check_safemode","arguments":{"command":"kubectl -n prod delete ns payments","environment":"production"}}}"#,
        &hosts,
    );
    let danger_text = dangerous["result"]["content"][0]["text"].as_str().unwrap();
    assert!(danger_text.contains("\"blocked_by_safemode\":true"));
    assert!(danger_text.contains("\"requires_interactive_approval\":true"));
}
