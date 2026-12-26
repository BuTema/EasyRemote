//! The little text protocol between the agent (in the user's session) and the lock-screen helper
//! (a SYSTEM process, see `secure.rs`) on 127.0.0.1. One command per line:
//!
//! ```text
//! AUTH <token>          first line; the token is the one in the user's %APPDATA%\EasyRemote\secure.token
//! M <dx> <dy>           mouse move        S <dx> <dy>   scroll (120 = one notch)
//! B <button> <1|0>      mouse button      K <key code> <1|0>   key (codes of PROTOCOL.md)
//! T <hex of UTF-8>      text
//! ```
//!
//! Only input that makes sense on the lock screen is carried (no volume or media keys).

use crate::proto::{Button, Key};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Move(i32, i32),
    Scroll(i32, i32),
    Button(Button, bool),
    Key(Key, bool),
    Text(String),
}

pub fn button_code(b: Button) -> u8 {
    match b {
        Button::Left => 0,
        Button::Right => 1,
        Button::Middle => 2,
    }
}

fn button_from(v: u8) -> Option<Button> {
    Some(match v {
        0 => Button::Left,
        1 => Button::Right,
        2 => Button::Middle,
        _ => return None,
    })
}

pub fn encode(op: &Op) -> String {
    match op {
        Op::Move(x, y) => format!("M {x} {y}\n"),
        Op::Scroll(x, y) => format!("S {x} {y}\n"),
        Op::Button(b, d) => format!("B {} {}\n", button_code(*b), *d as u8),
        Op::Key(k, d) => format!("K {} {}\n", k.code(), *d as u8),
        Op::Text(t) => format!("T {}\n", hex::encode(t.as_bytes())),
    }
}

pub fn parse(line: &str) -> Option<Op> {
    let mut p = line.trim().split(' ');
    let cmd = p.next()?;
    let a = p.next()?;
    let b = p.next();
    let flag = |s: Option<&str>| match s? {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    };
    Some(match cmd {
        "M" => Op::Move(a.parse().ok()?, b?.parse().ok()?),
        "S" => Op::Scroll(a.parse().ok()?, b?.parse().ok()?),
        "B" => Op::Button(button_from(a.parse().ok()?)?, flag(b)?),
        "K" => Op::Key(Key::from_code(a.parse().ok()?)?, flag(b)?),
        "T" => {
            let bytes = hex::decode(a).ok()?;
            if bytes.len() > crate::proto::MAX_TEXT_BYTES {
                return None;
            }
            Op::Text(String::from_utf8(bytes).ok()?)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_operation_round_trips() {
        let ops = [
            Op::Move(-5, 12),
            Op::Scroll(0, -120),
            Op::Button(Button::Right, true),
            Op::Button(Button::Left, false),
            Op::Key(Key::Enter, true),
            Op::Key(Key::F11, false),
            Op::Text("пароль 123 ✓\n".into()),
        ];
        for op in ops {
            let line = encode(&op);
            assert!(line.ends_with('\n') && !line[..line.len() - 1].contains('\n'));
            assert_eq!(parse(&line).as_ref(), Some(&op), "{line}");
        }
    }

    #[test]
    fn garbage_is_rejected() {
        for l in ["", "X 1 2", "M 1", "M a b", "B 9 1", "B 0 2", "K 99 1", "K 0 1", "T zz", "T", "AUTH abc"] {
            assert_eq!(parse(l), None, "{l:?}");
        }
        assert_eq!(parse(&format!("T {}", "41".repeat(300))), None);
    }
}
