//! Compiles the Slint UI, and gives both exes the logo as their icon and a
//! version resource (the Start menu, Settings → Apps, Explorer).
//!
//! The resource file (`.res`) is written here directly from
//! `assets/logo.ico` (made by a test in src/tray.rs): no resource compiler
//! and no extra crate. The MSVC linker takes a `.res` as an input.

use std::path::Path;

fn main() {
    slint_build::compile("ui/app.slint").expect("Slint UI failed to compile");

    println!("cargo:rerun-if-changed=assets/logo.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = std::fs::read("assets/logo.ico").expect("assets/logo.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    for (bin, description) in [
        ("claude-usage", "Claude Usage"),
        ("claude-usage-bridge", "Claude Usage status line bridge"),
    ] {
        let res = resources(&ico, &version, bin, description);
        let path = Path::new(&out).join(format!("{bin}.res"));
        std::fs::write(&path, res).expect("write .res");
        println!("cargo:rustc-link-arg-bin={bin}={}", path.display());
    }
}

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
/// English (United States).
const LANGUAGE: u16 = 0x0409;

fn resources(ico: &[u8], version: &str, bin: &str, description: &str) -> Vec<u8> {
    let mut res = Vec::new();
    // A .res file starts with an empty entry.
    entry(&mut res, 0, 0, 0, &[]);

    // Icons: each image as RT_ICON 1..n, the directory as RT_GROUP_ICON 1.
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut group = vec![0, 0, 1, 0];
    group.extend_from_slice(&(count as u16).to_le_bytes());
    for i in 0..count {
        let e = &ico[6 + 16 * i..22 + 16 * i];
        let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let offset = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        let id = i as u16 + 1;
        entry(&mut res, RT_ICON, id, 0x1010, &ico[offset..offset + size]);
        // GRPICONDIRENTRY: the ICONDIRENTRY's first 12 bytes, then the id.
        group.extend_from_slice(&e[..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, 1, 0x1030, &group);
    entry(&mut res, RT_VERSION, 1, 0x0030, &version_info(version, bin, description));
    res
}

/// One resource: header (ordinal type and name), then the data, both
/// padded to 4 bytes.
fn entry(res: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    res.extend_from_slice(&[0xff, 0xff]);
    res.extend_from_slice(&kind.to_le_bytes());
    res.extend_from_slice(&[0xff, 0xff]);
    res.extend_from_slice(&name.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    res.extend_from_slice(&flags.to_le_bytes());
    res.extend_from_slice(&(if kind == 0 { 0 } else { LANGUAGE }).to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // Version
    res.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    res.extend_from_slice(data);
    pad(res);
}

fn pad(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// A block of the version resource: length, value length, type (1: text),
/// key, the value and the children, each 4-byte aligned.
fn block(key: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend_from_slice(&value_len.to_le_bytes());
    b.extend_from_slice(&(text as u16).to_le_bytes());
    b.extend_from_slice(&utf16z(key));
    pad(&mut b);
    b.extend_from_slice(value);
    for c in children {
        pad(&mut b);
        b.extend_from_slice(c);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn version_info(version: &str, bin: &str, description: &str) -> Vec<u8> {
    let mut parts = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let (a, b, c) = (
        parts.next().unwrap_or(0) as u32,
        parts.next().unwrap_or(0) as u32,
        parts.next().unwrap_or(0) as u32,
    );
    let (ms, ls) = (a << 16 | b, c << 16);
    // VS_FIXEDFILEINFO.
    let mut fixed = Vec::new();
    for v in [
        0xFEEF_04BDu32, // signature
        0x0001_0000,    // structure version
        ms,
        ls, // file version
        ms,
        ls,          // product version
        0x3F,        // flags mask
        0,           // flags
        0x0004_0004, // VOS_NT_WINDOWS32
        1,           // VFT_APP
        0,
        0,
        0, // subtype, date
    ] {
        fixed.extend_from_slice(&v.to_le_bytes());
    }
    let text = |key: &str, value: &str| {
        let v = utf16z(value);
        block(key, &v, (v.len() / 2) as u16, true, &[])
    };
    let exe = format!("{bin}.exe");
    let strings = block(
        "040904B0",
        &[],
        0,
        true,
        &[
            text("FileDescription", description),
            text("FileVersion", version),
            text("InternalName", bin),
            text("OriginalFilename", &exe),
            text("ProductName", "Claude Usage"),
            text("ProductVersion", version),
        ],
    );
    let string_info = block("StringFileInfo", &[], 0, true, &[strings]);
    let translation = block("Translation", &[0x09, 0x04, 0xB0, 0x04], 4, false, &[]);
    let var_info = block("VarFileInfo", &[], 0, true, &[translation]);
    block("VS_VERSION_INFO", &fixed, fixed.len() as u16, false, &[string_info, var_info])
}
