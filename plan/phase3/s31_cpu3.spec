const _: () = {
    let mut encoding = 0;
    while encoding <= u8::MAX {
@@@@
const _: () = {
    /// Every value of the three bits the architecture defines encodings in.
    const ENCODINGS: u8 = 8;
    let mut encoding = 0;
    while encoding < ENCODINGS {
@@@@
        }
        if encoding == u8::MAX {
            break;
        }
        encoding += 1;
@@@@
        }
        encoding += 1;
