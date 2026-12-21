//! Clean-room RFC 854 / 855 / 1073 (`NAWS`) / 1091 (`TTYPE`) Telnet state machine.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::Protocol;

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::Telnet;

/// Telnet Interpret As Command (`IAC`, `0xFF`).
pub const TELNET_IAC: u8 = 0xFF;
/// Telnet Subnegotiation End (`SE`, `0xF0`).
pub const TELNET_SE: u8 = 0xF0;
/// Telnet Subnegotiation Begin (`SB`, `0xFA`).
pub const TELNET_SB: u8 = 0xFA;
/// Telnet `WILL` (`0xFB`).
pub const TELNET_WILL: u8 = 0xFB;
/// Telnet `WONT` (`0xFC`).
pub const TELNET_WONT: u8 = 0xFC;
/// Telnet `DO` (`0xFD`).
pub const TELNET_DO: u8 = 0xFD;
/// Telnet `DONT` (`0xFE`).
pub const TELNET_DONT: u8 = 0xFE;

/// Option: Suppress Go Ahead (`SGA`, 3).
pub const OPT_SGA: u8 = 3;
/// Option: Terminal Type (`TTYPE`, 24).
pub const OPT_TTYPE: u8 = 24;
/// Option: Negotiate About Window Size (`NAWS`, 31).
pub const OPT_NAWS: u8 = 31;

/// Encodes an RFC 1073 `NAWS` window size subnegotiation frame.
pub fn encode_naws(cols: u16, rows: u16) -> Vec<u8> {
    let mut out = vec![TELNET_IAC, TELNET_SB, OPT_NAWS];
    for b in cols.to_be_bytes().into_iter().chain(rows.to_be_bytes()) {
        out.push(b);
        if b == TELNET_IAC {
            out.push(TELNET_IAC);
        }
    }
    out.push(TELNET_IAC);
    out.push(TELNET_SE);
    out
}

/// Strips Telnet IAC command sequences from `input`, returning `(display_bytes, reply_bytes)`.
pub fn process_telnet_stream(input: &[u8], cols: u16, rows: u16) -> (Vec<u8>, Vec<u8>) {
    let mut display = Vec::with_capacity(input.len());
    let mut replies = Vec::new();
    let mut i = 0;

    while i < input.len() {
        if input[i] != TELNET_IAC {
            display.push(input[i]);
            i += 1;
            continue;
        }
        let Some(&cmd) = input.get(i + 1) else {
            break;
        };
        match cmd {
            TELNET_IAC => {
                display.push(TELNET_IAC);
                i += 2;
            }
            TELNET_DO => {
                if let Some(&opt) = input.get(i + 2) {
                    if opt == OPT_NAWS {
                        replies.extend_from_slice(&[TELNET_IAC, TELNET_WILL, OPT_NAWS]);
                        replies.extend_from_slice(&encode_naws(cols, rows));
                    } else if opt == OPT_SGA || opt == OPT_TTYPE {
                        replies.extend_from_slice(&[TELNET_IAC, TELNET_WILL, opt]);
                    } else {
                        replies.extend_from_slice(&[TELNET_IAC, TELNET_WONT, opt]);
                    }
                    i += 3;
                } else {
                    break;
                }
            }
            TELNET_WILL => {
                if let Some(&opt) = input.get(i + 2) {
                    if opt == OPT_SGA {
                        replies.extend_from_slice(&[TELNET_IAC, TELNET_DO, opt]);
                    } else {
                        replies.extend_from_slice(&[TELNET_IAC, TELNET_DONT, opt]);
                    }
                    i += 3;
                } else {
                    break;
                }
            }
            TELNET_WONT | TELNET_DONT => {
                i += 3;
            }
            TELNET_SB => {
                // Skip until IAC SE.
                i += 2;
                while i + 1 < input.len() {
                    if input[i] == TELNET_IAC && input[i + 1] == TELNET_SE {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
            }
            _ => i += 2,
        }
    }
    (display, replies)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiates_naws_and_strips_iac_bytes() {
        let incoming = [TELNET_IAC, TELNET_DO, OPT_NAWS, b'O', b'K'];
        let (display, replies) = process_telnet_stream(&incoming, 120, 40);
        assert_eq!(display, b"OK");
        assert!(replies.starts_with(&[
            TELNET_IAC,
            TELNET_WILL,
            OPT_NAWS,
            TELNET_IAC,
            TELNET_SB,
            OPT_NAWS
        ]));
    }
}
