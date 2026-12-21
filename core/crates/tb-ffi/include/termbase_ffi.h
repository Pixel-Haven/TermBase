/*
 * TermBase Zero-Copy C Terminal Frame ABI (v1)
 * Apache-2.0 — PixelHaven (https://termbase.app)
 *
 * Canonical C layout mirrored by `tb_term::TermCell` in Rust.
 * Consumed directly by Swift (Metal/CoreText) and C# WinUI 3 ([LibraryImport("tb_ffi")]).
 */

#ifndef TERMBASE_FFI_H
#define TERMBASE_FFI_H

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

#ifdef __cplusplus
}
#endif

#endif /* TERMBASE_FFI_H */
