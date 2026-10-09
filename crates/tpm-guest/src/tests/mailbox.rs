//! The mailbox, used as the hypervisor uses it: each request written at the
//! offsets the layout gives, and answered by the code the enclave answers it
//! with.

use core::cell::RefCell;
use std::{string::String, vec, vec::Vec};

use super::support;
use crate::{
    host::{self, Command, Generation, NO_SESSIONS, Reader, SESSIONS, algorithm},
    layout::{self, mailbox, request},
};

unsafe extern "C" {
    fn EnclaveServe(
        mailbox: *mut u8,
        window: *mut u8,
        window_size: u32,
        log: extern "C" fn(*const u8, u32),
    );
}

/// `TPM2_GetCapability`.
const GET_CAPABILITY: u32 = 0x17A;
/// `TPM2_PCR_Read`.
const PCR_READ: u32 = 0x17E;
/// `TPM2_HierarchyChangeAuth`.
const HIERARCHY_CHANGE_AUTH: u32 = 0x129;

/// Response codes.
const SIZE: u32 = 0x095;
const VALUE: u32 = 0x084;
const COMMAND_CODE: u32 = 0x143;
const CANCELED: u32 = 0x909;

/// Where the guest's registers and buffer are in the window, as they are in the
/// layout a TPM of the platform's profile has: the register that starts a
/// command among the registers of locality zero, and one buffer for the
/// command and the response after them.
const START: usize = 0x4C;
const BUFFER: usize = 0x80;
const BUFFER_SIZE: usize = 0xF80;

std::thread_local! {
    /// What the enclave logged, line by line.
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn log(text: *const u8, size: u32) {
    // SAFETY: the enclave hands over `size` bytes of text at `text`, live for
    // the call.
    let bytes = unsafe { core::slice::from_raw_parts(text, size as usize) };
    LOG.with(|log| {
        log.borrow_mut()
            .push(String::from_utf8_lossy(bytes).into_owned());
    });
}

/// Memory the hypervisor and the enclave share, aligned for the largest of the
/// numbers in it.
struct Shared(Vec<u64>);

impl Shared {
    fn new(size: u64) -> Self {
        Self(vec![0; usize::try_from(size / 8).expect("a small region")])
    }

    fn bytes(&mut self) -> &mut [u8] {
        let size = self.0.len() * 8;
        // SAFETY: the bytes are those of the numbers, which are borrowed for as
        // long as the bytes are.
        unsafe { core::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), size) }
    }
}

/// The mailbox and the window, and the requests made through them.
struct Enclave {
    mailbox: Shared,
    window: Shared,
    sequence: u32,
}

impl Enclave {
    fn new() -> Self {
        Self {
            mailbox: Shared::new(layout::MAILBOX.size),
            window: Shared::new(layout::CRB_WINDOW.size),
            sequence: 0,
        }
    }

    fn set(&mut self, offset: usize, value: u32) {
        self.mailbox.bytes()[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn get(&mut self, offset: usize) -> u32 {
        u32::from_le_bytes(
            self.mailbox.bytes()[offset..offset + 4]
                .try_into()
                .expect("four bytes"),
        )
    }

    /// Makes a request with `input` and answers it, and returns its status and
    /// what was logged.
    fn request(&mut self, kind: u32, input: &[u8]) -> (u32, Vec<String>) {
        self.mailbox.bytes()[mailbox::INPUT..mailbox::INPUT + input.len()].copy_from_slice(input);
        self.set(
            mailbox::INPUT_SIZE,
            u32::try_from(input.len()).expect("a size"),
        );
        self.set(mailbox::REQUEST, kind);
        self.sequence += 1;
        self.set(mailbox::REQUEST_SEQUENCE, self.sequence);
        let window_size = u32::try_from(layout::CRB_WINDOW.size).expect("a size");
        // SAFETY: the TPM is held by the caller, and the mailbox and the window
        // are as large as the layout says, and live for the call.
        unsafe {
            EnclaveServe(
                self.mailbox.bytes().as_mut_ptr(),
                self.window.bytes().as_mut_ptr(),
                window_size,
                log,
            );
        }
        let logged = LOG.with(RefCell::take);
        (self.get(mailbox::STATUS), logged)
    }

    /// Powers the TPM on, and returns what it logged.
    fn init(&mut self) -> Vec<String> {
        self.mailbox.bytes()[mailbox::TICKS_PER_SECOND..mailbox::TICKS_PER_SECOND + 8]
            .copy_from_slice(&1_000_000_000_u64.to_le_bytes());
        let (status, logged) = self.request(request::INIT, &[]);
        assert_eq!(status, 0, "{logged:?}");
        logged
    }

    /// Runs `command` as the guest would, with its response buffer `capacity`
    /// bytes, and returns the response the window has.
    fn execute(&mut self, command: &[u8], capacity: usize) -> Vec<u8> {
        self.direct(BUFFER, capacity, START);
        self.window.bytes()[START] = 1;
        let (status, _) = self.request(request::EXECUTE, command);
        assert_eq!(status, 0);
        assert_eq!(self.window.bytes()[START], 0, "the command is not ended");
        let size = self.get(mailbox::RESPONSE_SIZE) as usize;
        self.window.bytes()[BUFFER..BUFFER + size].to_vec()
    }

    /// Says where in the window the response buffer and the register are.
    fn direct(&mut self, offset: usize, capacity: usize, start: usize) {
        for (field, value) in [
            (mailbox::RESPONSE_OFFSET, offset),
            (mailbox::RESPONSE_CAPACITY, capacity),
            (mailbox::START_OFFSET, start),
        ] {
            self.set(field, u32::try_from(value).expect("an offset"));
        }
    }
}

/// The response code of a response.
fn code(response: &[u8]) -> u32 {
    u32::from_be_bytes(response[6..10].try_into().expect("a header"))
}

/// Runs a test with a mailbox, for each generation, on a TPM that is held.
fn each_generation(mut test: impl FnMut(Generation, &mut Enclave)) {
    for generation in Generation::supported() {
        let held = host::exclusive();
        generation.select(&held);
        test(generation, &mut Enclave::new());
    }
}

#[test]
fn powers_the_tpm_on_and_says_with_what() {
    each_generation(|generation, enclave| {
        let name = match generation {
            Generation::Avx2 => "AVX2",
            Generation::Avx512 => "AVX-512",
        };
        assert_eq!(
            enclave.init(),
            [std::format!(
                "TPM running, computing with the generation for {name}"
            )]
        );
    });
}

#[test]
fn needs_the_rate_of_the_clock() {
    each_generation(|_, enclave| {
        assert_eq!(enclave.request(request::INIT, &[]).0, VALUE);
    });
}

#[test]
fn runs_a_command_and_ends_it_in_the_window() {
    each_generation(|_, enclave| {
        enclave.init();
        let response = enclave.execute(
            &Command::new(NO_SESSIONS, GET_CAPABILITY)
                .u32(6)
                .u32(0x100)
                .u32(1)
                .build(),
            BUFFER_SIZE,
        );
        assert_eq!(code(&response), 0);
        assert_eq!(
            u32::from_be_bytes(response[2..6].try_into().expect("a size")) as usize,
            response.len()
        );
        assert_eq!(&response[response.len() - 4..], b"2.0\0");
    });
}

#[test]
fn says_when_a_response_is_larger_than_its_buffer() {
    each_generation(|_, enclave| {
        enclave.init();
        let response = enclave.execute(
            &Command::new(NO_SESSIONS, GET_CAPABILITY)
                .u32(5)
                .u32(0)
                .u32(1)
                .build(),
            16,
        );
        assert_eq!(response.len(), 10);
        assert_eq!(code(&response), SIZE);
    });
}

#[test]
fn writes_nothing_where_it_is_misdirected() {
    each_generation(|_, enclave| {
        enclave.init();
        let window = usize::try_from(layout::CRB_WINDOW.size).expect("a size");
        let command = Command::new(NO_SESSIONS, GET_CAPABILITY)
            .u32(6)
            .u32(0x100)
            .u32(1)
            .build();
        for (offset, capacity, start) in [
            (window, BUFFER_SIZE, START),
            (BUFFER, window, START),
            (BUFFER, BUFFER_SIZE, window),
            (BUFFER, BUFFER_SIZE, START + 1),
            (BUFFER, BUFFER_SIZE, BUFFER + 8),
            (BUFFER, 9, START),
        ] {
            enclave.direct(offset, capacity, start);
            enclave.window.bytes()[START] = 1;
            assert_eq!(
                enclave.request(request::EXECUTE, &command).0,
                VALUE,
                "{offset:#x} {capacity:#x} {start:#x}"
            );
            assert_eq!(enclave.window.bytes()[START], 1);
            assert!(
                enclave.window.bytes()[BUFFER..]
                    .iter()
                    .all(|byte| *byte == 0)
            );
        }
    });
}

#[test]
fn takes_over_from_the_machine_s_tpm_as_it_is_asked() {
    each_generation(|_, enclave| {
        enclave.init();
        let selection = [0, 0, 0, 1, 0, 0x0B, 3, 0xFF, 0xFF, 0xFF];
        assert_eq!(enclave.request(request::ALLOCATE_PCRS, &selection).0, 0);

        // A read of one register, as the last read of a bank may be.
        let value = [0x42_u8; 32];
        let mut read = vec![
            0, 0, 0, 9, 0, 0, 0, 1, 0, 0x0B, 3, 0x80, 0, 0, 0, 0, 0, 1, 0, 32,
        ];
        read.extend_from_slice(&value);
        assert_eq!(enclave.request(request::IMPORT_PCRS, &read).0, 0);

        let enables = 0x8000_000F_u32.to_be_bytes();
        assert_eq!(enclave.request(request::LOCKDOWN, &enables).0, 0);

        let response = enclave.execute(
            &Command::new(NO_SESSIONS, PCR_READ)
                .u32(1)
                .u16(algorithm::SHA256)
                .u8(3)
                .bytes(&[0x80, 0, 0])
                .build(),
            BUFFER_SIZE,
        );
        let mut body = Reader::new(&response[10..]);
        body.take(4 + 4 + 2 + 1 + 3);
        assert_eq!(body.u32(), 1);
        assert_eq!(body.sized(), value);

        let response = enclave.execute(
            &Command::new(SESSIONS, HIERARCHY_CHANGE_AUTH)
                .u32(0x4000_000C)
                .password_session()
                .sized(&[])
                .build(),
            BUFFER_SIZE,
        );
        assert_ne!(code(&response), 0, "the platform's authorization is known");
    });
}

#[test]
fn stops_a_command_while_the_mailbox_says_to() {
    each_generation(|_, enclave| {
        enclave.init();
        let command = support::create_primary_command(&support::rsa_template(2048));
        enclave.set(mailbox::CANCEL, 1);
        assert_eq!(code(&enclave.execute(&command, BUFFER_SIZE)), CANCELED);
        enclave.set(mailbox::CANCEL, 0);
        assert_eq!(code(&enclave.execute(&command, BUFFER_SIZE)), 0);
    });
}

#[test]
fn refuses_what_it_does_not_know() {
    each_generation(|_, enclave| {
        enclave.init();
        assert_eq!(enclave.request(99, &[]).0, COMMAND_CODE);
        let too_large = u32::try_from(mailbox::INPUT_CAPACITY + 1).expect("a size");
        enclave.set(mailbox::INPUT_SIZE, too_large);
        enclave.set(mailbox::REQUEST, request::LOCKDOWN);
        let window_size = u32::try_from(layout::CRB_WINDOW.size).expect("a size");
        // SAFETY: as in `Enclave::request`.
        unsafe {
            EnclaveServe(
                enclave.mailbox.bytes().as_mut_ptr(),
                enclave.window.bytes().as_mut_ptr(),
                window_size,
                log,
            );
        }
        assert_eq!(enclave.get(mailbox::STATUS), SIZE);
    });
}
