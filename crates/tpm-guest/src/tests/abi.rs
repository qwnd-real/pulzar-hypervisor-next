//! The calling convention: the TPM and the cryptography under it are C and
//! assembly that the rest of the image calls, and the convention of Windows,
//! which they are built for, says which registers a call leaves as they were.
//! The non-volatile vector registers, `xmm6` to `xmm15`, are ones that assembly
//! is apt to forget.

use core::cell::Cell;

use super::{
    platform,
    support::{self, curve},
    vectors,
};
use crate::host::{Generation, Sources, Tpm, algorithm, unhex};

/// What `xmm6` to `xmm15` are set to before the call, a pattern in each.
#[repr(C, align(16))]
struct Patterns([[u8; 16]; 10]);

fn patterns() -> Patterns {
    let mut patterns = [[0_u8; 16]; 10];
    for (register, pattern) in patterns.iter_mut().enumerate() {
        for (byte, value) in pattern.iter_mut().enumerate() {
            *value = u8::try_from(register * 16 + byte).expect("a small number") ^ 0x5A;
        }
    }
    Patterns(patterns)
}

/// Compares a register to what it was set to and sets a bit of `r13` if they
/// differ.
macro_rules! compare {
    ($register:literal, $offset:literal, $bit:literal) => {
        concat!(
            "pcmpeqb ",
            $register,
            ", [r12 + ",
            $offset,
            "]
",
            "pmovmskb ecx, ",
            $register,
            "
",
            "xor ecx, 0xFFFF
",
            "neg ecx
",
            "sbb ecx, ecx
",
            "and ecx, ",
            $bit,
            "
",
            "or r13d, ecx"
        )
    };
}

macro_rules! load {
    ($register:literal, $offset:literal) => {
        concat!("movaps ", $register, ", [r12 + ", $offset, "]")
    };
}

std::thread_local! {
    /// The action the call is to run, as a pointer to a reference to it.
    static ACTION: Cell<*mut ()> = const { Cell::new(core::ptr::null_mut()) };
}

extern "C" fn run_action() {
    // SAFETY: `clobbered()` points this at a live `&mut dyn FnMut()` before the
    // call that comes here, on this thread.
    unsafe { (*ACTION.with(Cell::get).cast::<&mut dyn FnMut()>())() };
}

/// The registers among `xmm6` to `xmm15` that `action` does not leave as they
/// were, as a mask with a bit for each.
fn clobbered(mut action: impl FnMut()) -> u64 {
    let mut action: &mut dyn FnMut() = &mut action;
    ACTION.with(|cell| cell.set((&raw mut action).cast()));
    let function: extern "C" fn() = run_action;
    let patterns = patterns();
    let mask: u64;
    // SAFETY: the registers the block changes are declared, the stack is made
    // ready for a call as the convention says, and the function it calls
    // returns.
    unsafe {
        core::arch::asm!(
            load!("xmm6", "0"),
            load!("xmm7", "16"),
            load!("xmm8", "32"),
            load!("xmm9", "48"),
            load!("xmm10", "64"),
            load!("xmm11", "80"),
            load!("xmm12", "96"),
            load!("xmm13", "112"),
            load!("xmm14", "128"),
            load!("xmm15", "144"),
            "sub rsp, 32",
            "call rax",
            "add rsp, 32",
            "xor r13d, r13d",
            compare!("xmm6", "0", "1"),
            compare!("xmm7", "16", "2"),
            compare!("xmm8", "32", "4"),
            compare!("xmm9", "48", "8"),
            compare!("xmm10", "64", "16"),
            compare!("xmm11", "80", "32"),
            compare!("xmm12", "96", "64"),
            compare!("xmm13", "112", "128"),
            compare!("xmm14", "128", "256"),
            compare!("xmm15", "144", "512"),
            in("rax") function,
            in("r12") &raw const patterns,
            out("r13") mask,
            out("xmm6") _,
            out("xmm7") _,
            out("xmm8") _,
            out("xmm9") _,
            out("xmm10") _,
            out("xmm11") _,
            out("xmm12") _,
            out("xmm13") _,
            out("xmm14") _,
            out("xmm15") _,
            clobber_abi("C"),
        );
    }
    ACTION.with(|cell| cell.set(core::ptr::null_mut()));
    mask
}

fn leaves_registers(
    tpm: &mut Tpm,
    generation: Generation,
    what: &str,
    mut action: impl FnMut(&mut Tpm),
) {
    let mask = clobbered(|| action(tpm));
    assert_eq!(
        mask, 0,
        "{what} clobbers xmm6 to xmm15, mask {mask:#b}, on {generation:?}"
    );
}

#[test]
fn leaves_the_non_volatile_vector_registers_as_they_were() {
    for generation in Generation::supported() {
        let mut tpm = Tpm::power_on(generation);
        let tpm = &mut tpm;
        let data = [7_u8; 300];
        for hash in [
            algorithm::SHA1,
            algorithm::SHA256,
            algorithm::SHA384,
            algorithm::SHA512,
        ] {
            leaves_registers(tpm, generation, "hashing", |tpm| {
                support::digest(tpm, hash, &data);
            });
        }

        let rsa = support::create_primary(tpm, &support::rsa_template(2048));
        let digest = unhex(vectors::MESSAGE_SHA256);
        leaves_registers(tpm, generation, "an RSA signature", |tpm| {
            support::sign(tpm, rsa, algorithm::RSASSA, algorithm::SHA256, &digest);
        });
        let signature = support::sign(tpm, rsa, algorithm::RSASSA, algorithm::SHA256, &digest);
        leaves_registers(tpm, generation, "RSA verification", |tpm| {
            assert_eq!(support::verify(tpm, rsa, &digest, &signature), 0);
        });
        support::flush(tpm, rsa);

        for (id, hash, digest) in [
            (curve::P256, algorithm::SHA256, vectors::MESSAGE_SHA256),
            (curve::P384, algorithm::SHA384, vectors::MESSAGE_SHA384),
        ] {
            let digest = unhex(digest);
            let key = support::create_primary(tpm, &support::ecc_template(id));
            leaves_registers(tpm, generation, "an ECDSA signature", |tpm| {
                support::sign(tpm, key, algorithm::ECDSA, hash, &digest);
            });
            let signature = support::sign(tpm, key, algorithm::ECDSA, hash, &digest);
            leaves_registers(tpm, generation, "ECDSA verification", |tpm| {
                assert_eq!(support::verify(tpm, key, &digest, &signature), 0);
            });
            leaves_registers(tpm, generation, "making an elliptic curve key", |tpm| {
                let key = support::create_primary(tpm, &support::ecc_template(id));
                support::flush(tpm, key);
            });
            support::flush(tpm, key);
        }
    }
}

#[test]
fn leaves_the_non_volatile_vector_registers_as_they_were_when_it_fails() {
    // A TPM that cannot get entropy fails as it is manufactured, and the
    // failure leaves the TPM by jumping back to where it was entered.
    for generation in Generation::supported() {
        let mut status = 0;
        let mask = clobbered(|| {
            status = Tpm::try_power_on_from(
                generation,
                &Sources {
                    ticks: None,
                    ticks_per_second: 1_000_000_000,
                    entropy: Some(platform::no_entropy),
                    cancel: core::ptr::null(),
                },
            )
            .1;
        });
        assert_eq!(status, 2, "the TPM was to fail, on {generation:?}");
        assert_eq!(
            mask, 0,
            "a failure clobbers xmm6 to xmm15, mask {mask:#b}, on {generation:?}"
        );
    }
}
