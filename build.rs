//! Gives the DLL its version information, which Windows shows in the properties of the file, under
//! "Details". A player who finds a strange `d3d9.dll` in the folder of a game sees there what it is and
//! where it comes from, and a virus scanner has less reason to be suspicious.
//!
//! This is what a compiler for resources makes of a `VERSIONINFO`. We write it ourselves, because this
//! compiler is not easy to find on Windows, and a crate for that would be one more dependency with a hand
//! in the file that players get.

use std::env::var;
use std::fs::write;
use std::iter::once;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let resources = PathBuf::from(var("OUT_DIR").unwrap()).join("version.res");
    write(&resources, resource_file(&version_information())).unwrap();
    let for_the_linker = match var("CARGO_CFG_TARGET_ENV").unwrap().as_str() {
        "msvc" => Some(resources),
        _ => object_file(resources),
    };
    match for_the_linker {
        Some(file) => println!("cargo::rustc-link-arg-cdylib={}", file.display()),
        None => println!("cargo::warning=no windres here, so the DLL has no version information"),
    }
}

/// The linker of MinGW does not take resources as they are
fn object_file(resources: PathBuf) -> Option<PathBuf> {
    let object = resources.with_extension("o");
    let convert = |tool: &str| {
        Command::new(tool)
            .args([
                "--input-format=res",
                "--output-format=coff",
                "--target=pe-i386",
            ])
            .args([&resources, &object])
            .status()
            .is_ok_and(|status| status.success())
    };
    let is_converted = ["i686-w64-mingw32-windres", "windres"]
        .into_iter()
        .any(convert);
    is_converted.then_some(object)
}

fn version_information() -> Vec<u8> {
    let of_cargo = |name: &str| var(format!("CARGO_PKG_{name}")).unwrap();
    let number = |name: &str| of_cargo(name).parse::<u32>().unwrap();
    let version = [
        number("VERSION_MAJOR") << 16 | number("VERSION_MINOR"),
        number("VERSION_PATCH") << 16,
    ];
    // VS_FIXEDFILEINFO: the signature, the version of the structure, the versions of the file and of the
    // product, which flags are valid, no flags, for 32-bit Windows, a DLL, and nothing more to say
    let numbers = [
        [0xfeef_04bd, 0x0001_0000].as_slice(),
        &version,
        &version,
        &[0x3f, 0, 0x0004_0004, 2, 0, 0, 0],
    ];
    let numbers = numbers.concat().into_iter().flat_map(u32::to_le_bytes);

    let copyright = format!(
        "Copyright (c) 2026 Alexandr Garbuzov, {}",
        of_cargo("REPOSITORY")
    );
    let strings = [
        ("CompanyName", "Alexandr Garbuzov"),
        (
            "FileDescription",
            "Borderless fullscreen for old DirectX 9 games",
        ),
        ("FileVersion", &of_cargo("VERSION")),
        ("InternalName", "d3d9.dll"),
        ("LegalCopyright", &copyright),
        ("OriginalFilename", "d3d9.dll"),
        ("ProductName", &of_cargo("NAME")),
        ("ProductVersion", &of_cargo("VERSION")),
    ];
    let strings = strings.map(|(name, text)| block(name, Value::Text(text), &[]));
    // In English of the United States, and in Unicode
    let table = block("040904b0", Value::Bytes(&[]), &strings);
    let translation = block("Translation", Value::Bytes(&[0x09, 0x04, 0xb0, 0x04]), &[]);
    let parts = [
        block("StringFileInfo", Value::Bytes(&[]), &[table]),
        block("VarFileInfo", Value::Bytes(&[]), &[translation]),
    ];
    block(
        "VS_VERSION_INFO",
        Value::Bytes(&numbers.collect::<Vec<_>>()),
        &parts,
    )
}

enum Value<'a> {
    Bytes(&'a [u8]),
    Text(&'a str),
}

/// A block of the version information, with other blocks inside. All of them begin at a multiple of
/// four bytes, and so does the value.
fn block(name: &str, value: Value, children: &[Vec<u8>]) -> Vec<u8> {
    let (is_text, value, length) = match value {
        Value::Bytes(bytes) => (0, bytes.to_vec(), bytes.len()),
        // The length of a text is in characters, with the zero at the end
        Value::Text(text) => (1, utf16(text), utf16(text).len() / 2),
    };
    let mut data = words(&[0, length as u16, is_text]);
    data.extend(utf16(name));
    fill_up(&mut data);
    data.extend(value);
    for child in children {
        fill_up(&mut data);
        data.extend(child);
    }
    let length = data.len() as u16;
    data[..2].copy_from_slice(&length.to_le_bytes());
    data
}

/// A `.res` file, which begins with an empty resource
fn resource_file(version_information: &[u8]) -> Vec<u8> {
    const VERSION: u16 = 16;
    const ENGLISH: u16 = 0x409;
    let header = |length: usize, kind: u16, name: u16, language: u16| {
        let lengths = [length as u32, 32].into_iter().flat_map(u32::to_le_bytes);
        // 0xffff is in front of a number in the place of a name
        let rest = words(&[0xffff, kind, 0xffff, name, 0, 0, 0, language, 0, 0, 0, 0]);
        lengths.chain(rest).collect::<Vec<_>>()
    };
    let mut file = header(0, 0, 0, 0);
    file.extend(header(version_information.len(), VERSION, 1, ENGLISH));
    file.extend(version_information);
    fill_up(&mut file);
    file
}

fn words(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn utf16(text: &str) -> Vec<u8> {
    words(&text.encode_utf16().chain(once(0)).collect::<Vec<_>>())
}

fn fill_up(data: &mut Vec<u8>) {
    data.resize(data.len().next_multiple_of(4), 0);
}
