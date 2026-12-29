//! The log file.

use crate::log::LIMIT;
use crate::tests::helpers::exclusive;
use std::env;
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::process;

/// An empty folder for a log file
fn folder(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("d3d9-borderless-{}-{name}", process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn file_starts_anew_and_lines_carry_the_time() {
    let _guard = exclusive();
    let dir = folder("one-program");
    let path = dir.join("d3d9_borderless.log");
    fs::write(&path, "the previous launch\n").unwrap();

    crate::log::init(&dir);
    crate::log!("{}x{}", 1024, 768);
    let text = fs::read_to_string(&path).unwrap();
    let (time, line) = text.lines().next().unwrap().split_once("] ").unwrap();
    assert_eq!(line, "1024x768");
    // Seconds. It cannot have taken long
    let seconds = time.strip_prefix('[').unwrap();
    assert_eq!(seconds.len(), "   0.000".len());
    assert!(
        (0.0..5.0).contains(&seconds.trim().parse().unwrap()),
        "{time}"
    );
}

/// Not every player may write into the folder of the game
#[test]
fn folder_for_temporary_files_is_the_second_choice() {
    let _guard = exclusive();
    let path = env::temp_dir().join("d3d9_borderless.log");
    fs::write(&path, "an old one\n").unwrap();
    crate::log::init(&env::temp_dir().join("d3d9-borderless-no-such-folder"));
    crate::log!("somebody may look here");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.ends_with("] somebody may look here\n"), "{text}");
    assert_eq!(text.lines().count(), 1);
}

/// A launcher and its game can be in the same folder. The game begins a new file while the launcher
/// goes on writing.
#[test]
fn lines_of_two_programs_get_along() {
    let _guard = exclusive();
    let dir = folder("two-programs");
    let path = dir.join("d3d9_borderless.log");
    crate::log::init(&dir);
    crate::log!("the launcher begins");
    fs::write(&path, "the game begins\n").unwrap();
    crate::log!("the launcher goes on");
    let mut game = OpenOptions::new().append(true).open(&path).unwrap();
    game.write_all(b"the game goes on\n").unwrap();
    crate::log!("the launcher ends");

    let text = fs::read_to_string(&path).unwrap();
    let lines = text.lines().map(|line| line.rsplit("] ").next().unwrap());
    let expected = [
        "the game begins",
        "the launcher goes on",
        "the game goes on",
        "the launcher ends",
    ];
    assert_eq!(lines.collect::<Vec<_>>(), expected);
}

/// Whatever a game does again and again, the disk does not get full
#[test]
fn file_does_not_grow_forever() {
    let _guard = exclusive();
    let dir = folder("many-lines");
    crate::log::init(&dir);
    for i in 0..LIMIT + 10 {
        crate::log!("line {i}");
    }
    let text = || fs::read_to_string(dir.join("d3d9_borderless.log")).unwrap();
    assert_eq!(text().lines().count(), LIMIT as usize + 1);
    assert!(text().contains("] too many lines"));

    // Nobody else tells whether the game has crashed
    crate::log::end();
    assert!(text().ends_with("] the game has ended\n"));
}
