//! The log file.

use crate::tests::helpers::exclusive;
use std::env;
use std::fs;
use std::process;

#[test]
fn file_starts_anew_and_lines_carry_the_time() {
    let _guard = exclusive();
    let dir = env::temp_dir().join(format!("d3d9-borderless-{}", process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("d3d9_borderless.log");
    fs::write(&path, "the previous launch\n").unwrap();

    crate::log::init(&dir);
    crate::log!("{}x{}", 1024, 768);
    let text = fs::read_to_string(&path).unwrap();
    let line = text.lines().next().unwrap();
    assert_eq!(line, "[   0.000] 1024x768");
}

/// A folder that cannot be written to is no reason to crash the game
#[test]
fn missing_folder_is_not_an_error() {
    let _guard = exclusive();
    crate::log::init(&env::temp_dir().join("d3d9-borderless-no-such-folder"));
    crate::log!("nobody will read this");
}
