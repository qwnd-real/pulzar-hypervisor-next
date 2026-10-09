//! Measurements of the commands that take time, per generation of the
//! cryptography. They assert nothing, and are run on purpose:
//!
//! ```text
//! cargo test --release -p tpm-guest -- --ignored --nocapture --test-threads=1 bench
//! ```

use std::{time::Instant, vec::Vec};

use super::{
    support::{self, curve},
    vectors,
};
use crate::host::{Generation, Sources, Tpm, algorithm, unhex};

/// The time `run` takes, repeated `count` times, as its quickest, median and
/// slowest, in milliseconds.
fn measure(count: usize, mut run: impl FnMut(usize)) -> (f64, f64, f64) {
    let mut times: Vec<f64> = (0..count)
        .map(|at| {
            let start = Instant::now();
            run(at);
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    (times[0], times[times.len() / 2], times[times.len() - 1])
}

fn report(what: &str, generation: Generation, (quickest, median, slowest): (f64, f64, f64)) {
    std::println!(
        "{what:<28} {generation:?}: quickest {quickest:.2} ms, median {median:.2} ms, slowest {slowest:.2} ms"
    );
}

/// Powers the TPM on, as a new one for each measurement of making a key, since
/// a primary key of one template is the same key every time.
fn power_on(generation: Generation) -> Tpm {
    Tpm::power_on_from(
        generation,
        &Sources {
            ticks: None,
            ticks_per_second: 1_000_000_000,
            entropy: None,
            cancel: core::ptr::null(),
        },
    )
}

#[test]
#[ignore = "a measurement"]
fn rsa_2048_key_generation() {
    // The time to find the primes of a key varies a great deal from key to key,
    // so it is the spread that matters. A key is a function of the seed of its
    // hierarchy and of its template, so a template that differs gives another.
    for generation in Generation::supported() {
        let mut tpm = power_on(generation);
        let result = measure(30, |at| {
            let mut template = support::rsa_template(2048);
            // The unique part of the template, its modulus, is empty; making it
            // one byte long, and different, makes another key.
            let last = template.len() - 2;
            template[last..].copy_from_slice(&[0, 1]);
            template.push(u8::try_from(at).expect("a small count") + 1);
            let size = u16::try_from(template.len() - 2).expect("a size");
            template[..2].copy_from_slice(&size.to_be_bytes());
            let key = support::create_primary(&mut tpm, &template);
            support::flush(&mut tpm, key);
        });
        report("RSA-2048 key generation", generation, result);
    }
}

#[test]
#[ignore = "a measurement"]
fn signing() {
    for generation in Generation::supported() {
        let mut tpm = power_on(generation);
        let digest = unhex(vectors::MESSAGE_SHA256);

        let key = support::create_primary(&mut tpm, &support::rsa_template(2048));
        let result = measure(200, |_| {
            support::sign(&mut tpm, key, algorithm::RSASSA, algorithm::SHA256, &digest);
        });
        report("RSA-2048 signature", generation, result);
        let signature = support::sign(&mut tpm, key, algorithm::RSASSA, algorithm::SHA256, &digest);
        let result = measure(200, |_| {
            assert_eq!(support::verify(&mut tpm, key, &digest, &signature), 0);
        });
        report("RSA-2048 verification", generation, result);
        support::flush(&mut tpm, key);

        for (name, id, hash) in [
            ("P-256", curve::P256, algorithm::SHA256),
            ("P-384", curve::P384, algorithm::SHA384),
        ] {
            let key = support::create_primary(&mut tpm, &support::ecc_template(id));
            let digest = unhex(if id == curve::P256 {
                vectors::MESSAGE_SHA256
            } else {
                vectors::MESSAGE_SHA384
            });
            let result = measure(200, |_| {
                support::sign(&mut tpm, key, algorithm::ECDSA, hash, &digest);
            });
            report(&std::format!("ECDSA {name} signature"), generation, result);
            let signature = support::sign(&mut tpm, key, algorithm::ECDSA, hash, &digest);
            let result = measure(200, |_| {
                assert_eq!(support::verify(&mut tpm, key, &digest, &signature), 0);
            });
            report(
                &std::format!("ECDSA {name} verification"),
                generation,
                result,
            );
            support::flush(&mut tpm, key);
        }
    }
}
