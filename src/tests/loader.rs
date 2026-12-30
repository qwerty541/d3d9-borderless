//! Who is in the middle of loading a library.

use crate::loader::is_at_work;
use crate::tests::helpers::in_dll_main;
use std::sync::mpsc::channel;
use std::thread::spawn;

#[test]
fn only_one_thread_is_in_the_middle_of_loading_a_library() {
    let is_at_work = || unsafe { is_at_work() };
    let ((ask, question), (answer, answers)) = (channel::<()>(), channel());
    let other_thread = spawn(move || {
        for () in question {
            answer.send(is_at_work()).unwrap();
        }
    });
    let ask_both = || {
        ask.send(()).unwrap();
        (is_at_work(), answers.recv().unwrap())
    };
    assert_eq!(ask_both(), (false, false));
    assert_eq!(in_dll_main(ask_both), (true, false));
    assert_eq!(ask_both(), (false, false));

    drop(ask);
    other_thread.join().unwrap();
}
