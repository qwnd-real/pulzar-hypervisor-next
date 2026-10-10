//! Evaluates two valid MAC suffixes using the existing compiled spoof crate.

fn main() {
    let seed = spoof::Seed::new([
        0x4d, 0x17, 0xc2, 0x83, 0x13, 0xf0, 0x9a, 0x5d, 0x0b, 0x76, 0xe1, 0x38,
        0xa9, 0x54, 0x2c, 0xdf,
    ]);
    let first = spoof::bytes(&[0x00, 0x03, 0xa7], &seed);
    let second = spoof::bytes(&[0x00, 0x12, 0xc2], &seed);
    println!("00:03:a7 -> {first:02x?}");
    println!("00:12:c2 -> {second:02x?}");
    println!("collision: {}", first == second);
}
