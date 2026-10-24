//! Stops the machine under the guest it runs in, as a failure of the
//! hypervisor would: every processor frozen where it is, and the crash report
//! — its text and the QR codes that carry it — drawn on whatever screen the
//! hypervisor can take over.
//!
//! The way to see that a stop works, and that its report can be read and its
//! codes scanned off the screen, before a real one is needed. Nothing comes
//! back from it: the machine stays stopped until it is reset.
//!
//! # What it needs to be run under
//!
//! A guest of an image built with `trusted-guest`, and not with `no-crash`.
//! Any other image refuses the call — the instruction has no privilege
//! restriction, so any process could otherwise stop the machine, and an image
//! without the report has nothing to show — and this tool then says so and
//! exits. Run
//! anywhere that is not a pulzar guest at all, the instruction raises an
//! invalid-opcode exception and the operating system ends this process.

use std::{env, process::ExitCode};

use hypercall::{Answer, Status};

/// The flag that says the machine may be stopped.
const CONFIRM: &str = "--yes";

/// Exit status when the flag was not given.
const USAGE: u8 = 2;

/// Exit status when the hypervisor refused the call.
const REFUSED: u8 = 3;

/// Exit status when something other than pulzar answered.
const FOREIGN: u8 = 4;

/// Exit status when the call came back served, which a stop never does.
const RETURNED: u8 = 5;

/// Stops the machine, or says why it was not stopped.
fn main() -> ExitCode {
    if !env::args().skip(1).any(|argument| argument == CONFIRM) {
        eprintln!(
            "test-crash: this stops the whole machine for good — every processor frozen and the \
             crash report drawn on the screen — and only a reset brings it back. Unsaved work is \
             lost. Run `test-crash {CONFIRM}` to go ahead."
        );
        return ExitCode::from(USAGE);
    }
    match hypercall::stop() {
        Answer::Status(Status::Denied) => {
            eprintln!(
                "test-crash: the hypervisor refused: only an image built with `trusted-guest`, and \
                 without `no-crash`, lets a guest stop the machine"
            );
            ExitCode::from(REFUSED)
        }
        Answer::Status(Status::Ok) => {
            eprintln!("test-crash: the call came back served, which a stop never does");
            ExitCode::from(RETURNED)
        }
        Answer::Status(status) => {
            eprintln!("test-crash: the hypervisor refused the call: {status}");
            ExitCode::from(REFUSED)
        }
        Answer::Unknown(word) => {
            eprintln!(
                "test-crash: something intercepted the call and answered {word:#018x}, which is \
                 not a status this interface defines — this is probably not a pulzar guest"
            );
            ExitCode::from(FOREIGN)
        }
    }
}
