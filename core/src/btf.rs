// Where the running kernel keeps the parent and the number of a process: read once, when the counter is loaded, from the
// description of its own types (/sys/kernel/btf/vmlinux). It changes from one kernel to the next, so it cannot be written down.
// Kernel ABI: the structures of netlink and bpf fix the integer widths; every value cast fits them
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap, clippy::cast_sign_loss)]

const STRUCT: u32 = 4;
use std::fs;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Task {
    pub parent: u32, // offset of task_struct.real_parent
    pub pid: u32,    // offset of task_struct.tgid
    pub comm: u32,   // offset of task_struct.comm, its name
}

pub fn task() -> Option<Task> {
    task_in(&fs::read("/sys/kernel/btf/vmlinux").ok()?)
}

// Header: magic u16, version u8, flags u8, then u32: header length, types offset and length, strings offset and length
fn task_in(b: &[u8]) -> Option<Task> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    if b.get(..2)? != [0x9f, 0xeb] {
        return None;
    }
    let head = u32_at(4)? as usize;
    let (types, types_len) = (head + u32_at(8)? as usize, u32_at(12)? as usize);
    let strings = head + u32_at(16)? as usize;
    let is = |name: u32, s: &str| {
        let at = strings + name as usize;
        b.get(at..at + s.len()) == Some(s.as_bytes()) && b.get(at + s.len()) == Some(&0)
    };
    let mut at = types;
    while at < types + types_len {
        let (name, info) = (u32_at(at)?, u32_at(at + 4)?);
        let (n, kind, bits) = ((info & 0xffff) as usize, info >> 24 & 0x1f, info >> 31 == 1);
        at += 12;
        if kind == STRUCT && is(name, "task_struct") {
            let field = |s: &str| {
                (0..n).map(|i| at + 12 * i).find(|&m| u32_at(m).is_some_and(|name| is(name, s))).and_then(|m| {
                    let offset = u32_at(m + 8)?;
                    Some(if bits { offset & 0xff_ffff } else { offset } / 8)
                })
            };
            return Some(Task { parent: field("real_parent")?, pid: field("tgid")?, comm: field("comm")? });
        }
        at += match kind {
            1 | 14 | 17 => 4,          // integer, variable, declaration tag
            3 => 12,                   // array
            4 | 5 | 15 | 19 => 12 * n, // structure, union, section, 64 bit enumeration
            6 | 13 => 8 * n,           // enumeration, function prototype
            _ => 0,
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fields_are_found_after_other_types() {
        let strings = b"\0task_struct\0real_parent\0tgid\0comm\0";
        let types: Vec<u32> = [
            vec![0, 1 << 24, 4, 32],           // an integer and its encoding
            vec![0, 5 << 24 | 1, 8, 13, 1, 0], // a union of one member, without the name
            vec![1, 4 << 24 | 3, 64, 25, 1, 8 * 20, 13, 1, 8 * 32, 30, 1, 8 * 48],
        ]
        .concat();
        let mut b = vec![0x9f, 0xeb, 1, 0];
        for v in [24, 0, types.len() as u32 * 4, types.len() as u32 * 4, strings.len() as u32].into_iter().chain(types) {
            b.extend(v.to_le_bytes());
        }
        b.extend(strings);
        assert_eq!(task_in(&b), Some(Task { parent: 32, pid: 20, comm: 48 }));
        assert_eq!(task_in(&b[..60]), None);
        assert_eq!(task_in(b""), None);
    }
}
