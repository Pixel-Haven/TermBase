#ifndef TERMBASE_FFI_H
#define TERMBASE_FFI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct TbTermHandle TbTermHandle;
typedef struct TbPtyHandle TbPtyHandle;
typedef struct TbSshSessionHandle TbSshSessionHandle;
typedef struct TbTunnelHandle TbTunnelHandle;
typedef struct TbRdpSessionHandle TbRdpSessionHandle;

typedef struct TbRdpFrameLease {
    const uint8_t *pixels;
    uint32_t width;
    uint32_t height;
    uint32_t stride;
    uint64_t dirty_gen;
    void *guard_ptr;
} TbRdpFrameLease;

typedef struct TbTermCell {
    uint32_t codepoint;
    uint32_t fg_rgb;
    uint32_t bg_rgb;
    uint16_t flags;
    uint8_t color_mode;
    uint8_t reserved;
} TbTermCell;

typedef struct TbTermFrameLease {
    const TbTermCell *cells;
    uint16_t cols;
    uint16_t rows;
    uint16_t cursor_col;
    uint16_t cursor_row;
    uint8_t cursor_visible;
    uint8_t in_alt_screen;
    uint64_t dirty_gen;
    void *guard_ptr;
} TbTermFrameLease;

uint32_t tb_abi_version(void);
TbTermHandle *tb_term_new(uint16_t cols, uint16_t rows);
void tb_term_free(TbTermHandle *handle);
void tb_term_feed(TbTermHandle *handle, const uint8_t *data, size_t len);
void tb_term_resize(TbTermHandle *handle, uint16_t cols, uint16_t rows);
TbTermFrameLease tb_term_lock_frame(TbTermHandle *handle);
void tb_term_unlock_frame(TbTermFrameLease lease);
int32_t tb_term_lock_frame_out(TbTermHandle *handle, TbTermFrameLease *out_lease);
void tb_term_unlock_frame_ptr(TbTermFrameLease *lease);

char *tb_safemode_evaluate_json(const char *command_utf8, uint8_t env_tier, uint8_t safe_mode_level, uint8_t biometric_policy);
char *tb_storage_default_path(void);
char *tb_storage_load_json(const char *path_utf8);
char *tb_storage_save_json(const char *path_utf8, const char *json_utf8);
char *tb_secret_set_json(const char *vault_path_utf8, const char *namespace_utf8, const char *account_utf8, const char *value_utf8);
char *tb_secret_get_json(const char *vault_path_utf8, const char *namespace_utf8, const char *account_utf8);
char *tb_secret_delete_json(const char *vault_path_utf8, const char *namespace_utf8, const char *account_utf8);
char *tb_import_formats_json(void);
char *tb_import_discover_local_json(void);
char *tb_import_parse_json(const char *format_utf8, const char *content_utf8, const char *filename_utf8, const char *vault_id_utf8);
char *tb_serial_list_ports_json(void);
char *tb_ssh_exec_json(const char *host_utf8, uint16_t port, const char *user_utf8, const char *password_utf8, const char *key_pem_utf8, const char *command_utf8);
char *tb_sftp_list_json(const char *host_utf8, uint16_t port, const char *user_utf8, const char *password_utf8, const char *remote_path_utf8);
char *tb_sftp_list_auth_json(const char *host_utf8, uint16_t port, const char *user_utf8, const char *password_utf8, const char *key_pem_utf8, const char *remote_path_utf8);
char *tb_ssh_keygen_ed25519_json(const char *comment_utf8);
char *tb_sftp_mkdir_json(const char *host_utf8, uint16_t port, const char *user_utf8, const char *password_utf8, const char *key_pem_utf8, const char *remote_path_utf8);
char *tb_sftp_remove_json(const char *host_utf8, uint16_t port, const char *user_utf8, const char *password_utf8, const char *key_pem_utf8, const char *remote_path_utf8);
char *tb_sftp_upload_file_json(const char *host_utf8, uint16_t port, const char *user_utf8, const char *password_utf8, const char *key_pem_utf8, const char *local_path_utf8, const char *remote_path_utf8);
char *tb_sftp_download_file_json(const char *host_utf8, uint16_t port, const char *user_utf8, const char *password_utf8, const char *key_pem_utf8, const char *remote_path_utf8, const char *local_path_utf8);
char *tb_ai_complete_json(const char *provider_utf8, const char *api_key_utf8, const char *base_url_utf8, const char *prompt_utf8, uint8_t env_tier);
char *tb_pkce_generate_json(const char *api_origin_utf8, const char *client_id_utf8, const char *redirect_uri_utf8, const char *provider_utf8);
char *tb_pkce_exchange_json(const char *api_origin_utf8, const char *client_id_utf8, const char *code_utf8, const char *redirect_uri_utf8, const char *verifier_utf8);
char *tb_oauth_refresh_json(const char *api_origin_utf8, const char *client_id_utf8, const char *refresh_token_utf8);
char *tb_updates_check_json(const char *api_origin_utf8, const char *platform_utf8, const char *arch_utf8, const char *current_version_utf8);
char *tb_updates_check_verified_json(const char *api_origin_utf8, const char *platform_utf8, const char *arch_utf8, const char *current_version_utf8, uint64_t current_build, const char *preferred_format_utf8);
char *tb_cloud_auth_providers_json(const char *api_origin_utf8);
char *tb_cloud_get_me_json(const char *api_origin_utf8, const char *bearer_utf8);
char *tb_cloud_probe_server_json(const char *api_origin_utf8);
char *tb_cloud_list_linked_servers_json(const char *api_origin_utf8, const char *bearer_utf8);
char *tb_cloud_add_linked_server_json(const char *api_origin_utf8, const char *bearer_utf8, const char *server_origin_utf8, const char *label_utf8, uint8_t include_personal_vault);
char *tb_cloud_update_linked_server_json(const char *api_origin_utf8, const char *bearer_utf8, const char *server_id_utf8, const char *label_utf8, int8_t include_personal_vault);
char *tb_cloud_delete_linked_server_json(const char *api_origin_utf8, const char *bearer_utf8, const char *server_id_utf8);
char *tb_cloud_list_orgs_json(const char *api_origin_utf8, const char *bearer_utf8);
char *tb_cloud_get_org_json(const char *api_origin_utf8, const char *bearer_utf8, const char *org_id_utf8);
char *tb_cloud_list_invitations_json(const char *api_origin_utf8, const char *bearer_utf8);
char *tb_cloud_accept_invitation_json(const char *api_origin_utf8, const char *bearer_utf8, const char *kind_utf8, const char *invitation_id_utf8);
char *tb_cloud_decline_invitation_json(const char *api_origin_utf8, const char *bearer_utf8, const char *kind_utf8, const char *invitation_id_utf8);
char *tb_cloud_list_sync_scopes_json(const char *api_origin_utf8, const char *bearer_utf8);
char *tb_cloud_generate_device_keys_json(void);
char *tb_cloud_ensure_device_identity_json(const char *existing_json_utf8);
char *tb_cloud_list_scope_recipients_json(const char *api_origin_utf8, const char *bearer_utf8, const char *scope_utf8);
char *tb_crypto_generate_vault_key_json(void);
char *tb_crypto_wrap_vault_key_json(const char *vk_b64_utf8, uint32_t kv, const char *recipient_dek_pub_b64_utf8, const char *sender_dsk_seed_b64_utf8, const char *scope_utf8, const char *origin_utf8);
char *tb_crypto_unwrap_vault_key_json(const char *wrap_json_utf8, const char *recipient_dek_seed_b64_utf8, const char *sender_dsk_pub_b64_utf8, const char *scope_utf8, const char *origin_utf8);
char *tb_crypto_seal_keychain_secret_json(const char *vk_b64_utf8, uint32_t kv, const char *origin_utf8, const char *scope_utf8, const char *record_id_utf8, const char *kind_utf8, const char *secret_utf8);
char *tb_crypto_open_keychain_secret_json(const char *vk_b64_utf8, const char *origin_utf8, const char *scope_utf8, const char *record_id_utf8, const char *kind_utf8, const char *envelope_json_utf8);
char *tb_cloud_register_device_json(const char *api_origin_utf8, const char *bearer_utf8, const char *payload_json_utf8);
char *tb_cloud_create_org_json(const char *api_origin_utf8, const char *bearer_utf8, const char *name_utf8, const char *slug_utf8);
char *tb_cloud_create_team_json(const char *api_origin_utf8, const char *bearer_utf8, const char *org_id_utf8, const char *name_utf8, const char *slug_utf8, const char *parent_team_id_utf8);
char *tb_cloud_sync_pull_json(const char *api_origin_utf8, const char *bearer_utf8, const char *scope_utf8, const char *cursor_utf8);
char *tb_cloud_sync_push_json(const char *api_origin_utf8, const char *bearer_utf8, const char *dsk_seed_b64_utf8, const char *scope_utf8, const char *payload_json_utf8);
TbSshSessionHandle *tb_ssh_session_open(const char *host_utf8, uint16_t port, const char *user_utf8, const char *password_utf8, const char *key_pem_utf8, uint16_t cols, uint16_t rows);
ptrdiff_t tb_ssh_session_read(TbSshSessionHandle *handle, uint8_t *out_buf, size_t cap);
int32_t tb_ssh_session_write(TbSshSessionHandle *handle, const uint8_t *data, size_t len);
int32_t tb_ssh_session_resize(TbSshSessionHandle *handle, uint16_t cols, uint16_t rows);
uint8_t tb_ssh_session_is_closed(TbSshSessionHandle *handle);
char *tb_ssh_session_status_json(TbSshSessionHandle *handle);
void tb_ssh_session_free(TbSshSessionHandle *handle);
TbTunnelHandle *tb_tunnel_start(const char *host_utf8, uint16_t port, const char *user_utf8, const char *password_utf8, const char *key_pem_utf8, const char *bind_addr_utf8, const char *target_host_utf8, uint16_t target_port);
char *tb_tunnel_stats_json(TbTunnelHandle *handle);
void tb_tunnel_free(TbTunnelHandle *handle);
TbRdpSessionHandle *tb_rdp_session_open(const char *host_utf8, uint16_t port, const char *domain_utf8, const char *user_utf8, const char *password_utf8, uint16_t width, uint16_t height, uint8_t enable_tls, uint8_t enable_nla);
TbRdpFrameLease tb_rdp_session_lock_frame(TbRdpSessionHandle *handle);
void tb_rdp_session_unlock_frame(TbRdpFrameLease lease);
int32_t tb_rdp_session_send_mouse(TbRdpSessionHandle *handle, uint8_t kind, uint16_t x, uint16_t y, uint8_t button, int16_t wheel_delta);
int32_t tb_rdp_session_send_key(TbRdpSessionHandle *handle, uint8_t scancode, uint8_t extended, uint8_t pressed);
int32_t tb_rdp_session_send_unicode(TbRdpSessionHandle *handle, uint16_t code_unit, uint8_t pressed);
int32_t tb_rdp_session_resize(TbRdpSessionHandle *handle, uint16_t width, uint16_t height);
int32_t tb_rdp_session_set_clipboard(TbRdpSessionHandle *handle, const char *text_utf8);
char *tb_rdp_session_take_clipboard(TbRdpSessionHandle *handle);
uint8_t tb_rdp_session_is_closed(TbRdpSessionHandle *handle);
char *tb_rdp_session_status_json(TbRdpSessionHandle *handle);
void tb_rdp_session_free(TbRdpSessionHandle *handle);
void tb_string_free(char *ptr);

TbPtyHandle *tb_pty_spawn(const char *shell_utf8, uint16_t cols, uint16_t rows);
ptrdiff_t tb_pty_read(TbPtyHandle *handle, uint8_t *out_buf, size_t cap);
int32_t tb_pty_write(TbPtyHandle *handle, const uint8_t *data, size_t len);
int32_t tb_pty_resize(TbPtyHandle *handle, uint16_t cols, uint16_t rows);
uint8_t tb_pty_is_closed(TbPtyHandle *handle);
void tb_pty_free(TbPtyHandle *handle);

#ifdef __cplusplus
}
#endif

#endif /* TERMBASE_FFI_H */
