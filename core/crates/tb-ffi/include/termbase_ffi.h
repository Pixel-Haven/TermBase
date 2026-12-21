/*
 * TermBase Zero-Copy C Terminal Frame ABI + Safe Mode + Local PTY Bridge (v1)
 * Apache-2.0 — PixelHaven (https://termbase.app)
 *
 * Canonical C layout mirrored by `tb_term::TermCell` and `tb_ffi` in Rust.
 * Consumed directly by Swift 6 (Metal/CoreText) and C# WinUI 3 ([LibraryImport("tb_ffi")]).
 */

#ifndef TERMBASE_FFI_H
#define TERMBASE_FFI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define TB_TERMINAL_FRAME_ABI_VERSION 1u

/* Exact 16-byte packed terminal cell matching Rust `#[repr(C)] struct TermCell`. */
typedef struct TbTermCell {
    uint32_t codepoint;
    uint32_t fg_rgb;
    uint32_t bg_rgb;
    uint16_t flags;
    uint8_t  color_mode;
    uint8_t  reserved;
} TbTermCell;

typedef struct TbTermHandle TbTermHandle;
typedef struct TbPtyHandle TbPtyHandle;

typedef struct TbTermFrameLease {
    const TbTermCell *cells;
    uint16_t cols;
    uint16_t rows;
    uint16_t cursor_col;
    uint16_t cursor_row;
    uint8_t  cursor_visible;
    uint8_t  in_alt_screen;
    uint64_t dirty_gen;
    void    *guard_ptr;
} TbTermFrameLease;

uint32_t tb_abi_version(void);

TbTermHandle *tb_term_new(uint16_t cols, uint16_t rows);
void tb_term_free(TbTermHandle *handle);
void tb_term_feed(TbTermHandle *handle, const uint8_t *data, size_t len);
void tb_term_resize(TbTermHandle *handle, uint16_t cols, uint16_t rows);
TbTermFrameLease tb_term_lock_frame(TbTermHandle *handle);
void tb_term_unlock_frame(TbTermFrameLease lease);

/* env_tier: 0=default, 1=local, 2=staging, 3=production. safe_mode_level: 0=off, 1=alert, 2=guarded. */
char *tb_safemode_evaluate_json(
    const char *command_utf8,
    uint8_t env_tier,
    uint8_t safe_mode_level,
    uint8_t biometric_policy
);
void tb_string_free(char *ptr);

/* Unix local PTY session bridge */
TbPtyHandle *tb_pty_spawn(const char *shell_utf8, uint16_t cols, uint16_t rows);
ptrdiff_t tb_pty_read(TbPtyHandle *handle, uint8_t *out_buf, size_t cap);
int32_t tb_pty_write(TbPtyHandle *handle, const uint8_t *data, size_t len);
int32_t tb_pty_resize(TbPtyHandle *handle, uint16_t cols, uint16_t rows);
void tb_pty_free(TbPtyHandle *handle);

#ifdef __cplusplus
}
#endif

#endif /* TERMBASE_FFI_H */
