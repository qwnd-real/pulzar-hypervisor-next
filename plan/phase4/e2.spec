<<<OLD
/// How wide the register an instruction named is.
===
/// The number the architecture encodes the register an instruction named as,
/// which is the number a control block reports an operand as.
///
/// # Errors
///
/// As [`read`].
pub(crate) fn number(register: Register) -> Result<u8, EmulateError> {
    about(register).map(|(number, _)| number)
}

/// How wide the register an instruction named is.
>>>
