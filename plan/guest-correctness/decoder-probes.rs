//! Decoder configuration checks using the repository's existing iced-x86.

use iced_x86::{Decoder, DecoderOptions};

fn main() {
    for bitness in [32, 64] {
        for (name, options) in [("NONE", DecoderOptions::NONE), ("AMD", DecoderOptions::AMD)] {
            for bytes in [&[0xf0, 0x0f, 0x20, 0xc0][..], &[0xf0, 0x0f, 0x22, 0xc0][..]] {
                let mut decoder = Decoder::with_ip(bitness, bytes, 0x1000, options);
                let instruction = decoder.decode();
                println!("bitness={bitness} option={name} bytes={bytes:02x?} error={:?} code={:?} operand0={:?} operand1={:?}", decoder.last_error(), instruction.code(), instruction.op0_register(), instruction.op1_register());
            }
        }
    }
}
