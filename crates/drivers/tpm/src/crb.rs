//! The command response buffer protocol, spoken to the machine's TPM.
//!
//! A command is written into the command buffer and started; the TPM writes
//! its response into the response buffer and says it has finished by clearing
//! the start register. Around that, the TCG's PC Client platform TPM profile
//! has the TPM asked to become ready before commands and idle after them, and,
//! where it has locality registers, has locality 0 asked for first and given
//! up last.
//!
//! What starts a command depends on the start method. Every one this driver
//! drives sets the start register; for the two that start through ACPI, the
//! device's start method is then run as well, which is what makes a firmware
//! TPM look at its buffer at all.
//!
//! Firmware TPMs started through ACPI move between their states as their start
//! method runs, so ready/idle requests are made only of a TPM started through
//! its register alone. Legacy method 2 uses a full Error field instead of the
//! profile's status bits, and exposes no profile locality registers.
//!
//! Everything is reached through uncached mappings of its own, made under the
//! address-space lock and released under it, and never across running a start
//! method: running bytecode takes the same lock to map what it touches.
//! Releasing is tied to dropping, so a TPM given up part way through opening it
//! is still left idle, its locality given back and its registers unmapped.

use alloc::{vec, vec::Vec};
use core::{ffi::CStr, hint::spin_loop, time::Duration};

use acpi::{Device, StartMethod, Tpm2};
use log::{info, warn};
use paging::{CacheType, Mapping, Protection};
use uefi_raw::{Guid, guid};
use x86_64::{PhysAddr, VirtAddr};

use crate::{
    TpmError,
    regs::{
        CONTROL_BYTES, CONTROL_IN_PAGE, Control, Interface, Invoke, LOCALITY_BYTES, LOCALITY_PAGE,
        Locality, LocalityRequest, LocalityState, Request, Status,
    },
};

/// The hardware identifier of a TPM 2.0 device in the namespace.
const DEVICE: &CStr = c"MSFT0101";

/// The interface of a TPM's ACPI start method, as the TCG's ACPI
/// specification names it.
const START_INTERFACE: Guid = guid!("6bbf6cab-5463-4714-b7cd-f0203c0368d4");

/// The revision of [`START_INTERFACE`] its start function is called with.
const START_REVISION: u64 = 1;

/// The function of [`START_INTERFACE`] that starts a command.
const START_FUNCTION: u64 = 1;

/// Bytes of the header every command and response begins with: a tag, the
/// whole size, and a code.
pub(crate) const HEADER_BYTES: usize = 10;

/// How long a locality, or a request to become ready or idle, may take:
/// the profile's `TIMEOUT_C`.
const STATE_TIMEOUT: Duration = Duration::from_millis(200);

/// How long a command may take: the profile's `TIMEOUT_B`, which bounds every
/// command this driver sends — none of them makes a key or touches
/// non-volatile memory.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(2);

/// Where the machine's TPM is: everything a TPM presented in its place, at
/// the same addresses, has to occupy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The control area, as the TPM2 table gives it.
    pub control: PhysAddr,
    /// Whether the control area follows locality registers in locality 0's
    /// page, as the profile lays a TPM out, with a page for each of the
    /// profile's five localities from there.
    pub localities: bool,
    /// The command buffer, as the control area gives it.
    pub command: Extent,
    /// The response buffer, as the control area gives it.
    pub response: Extent,
}

/// A buffer of the TPM's: where it is and how many bytes it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    /// Its first byte.
    pub at: PhysAddr,
    /// How many bytes it holds.
    pub size: u32,
}

/// The machine's TPM, opened: locality 0 held where it has localities, ready
/// for commands, and its buffers mapped.
pub struct Crb {
    /// Where everything of it is.
    layout: Layout,
    /// The command buffer.
    command: Buffer,
    /// The response buffer.
    response: Buffer,
    /// The device whose start method follows the start register, for the
    /// start methods that have one.
    device: Option<Device>,
    /// The control area. Dropped after the buffers and before the localities,
    /// which is the order the profile has a TPM idled and given back in.
    control: ControlArea,
    /// Locality 0's registers, if the TPM has them.
    localities: Option<Localities>,
}

impl Crb {
    /// Opens the TPM the table describes.
    ///
    /// # Errors
    ///
    /// [`TpmError::Unsupported`] for a start method that is not built on a
    /// command response buffer this driver drives, [`TpmError::NoControlArea`]
    /// or [`TpmError::Misaligned`] for a control area that is absent or cannot
    /// hold registers, [`TpmError::NoDevice`] if the TPM is started by ACPI and
    /// the namespace has no TPM device, [`TpmError::Buffer`] for a buffer that
    /// cannot hold a header, and otherwise whatever mapping, the namespace or
    /// the TPM itself reported.
    pub fn open(tpm2: &Tpm2) -> Result<Self, TpmError> {
        let method = tpm2.start_method();
        let acpi = match method {
            StartMethod::Crb => false,
            StartMethod::Acpi | StartMethod::CrbAcpi => true,
            StartMethod::Other(_) => return Err(TpmError::Unsupported { method }),
        };
        let at = tpm2.control_area().ok_or(TpmError::NoControlArea)?;
        if !at.as_u64().is_multiple_of(4) {
            return Err(TpmError::Misaligned { at: at.as_u64() });
        }
        let device = acpi
            .then(|| Device::find(DEVICE)?.ok_or(TpmError::NoDevice))
            .transpose()?;
        let localities = if method == StartMethod::Acpi {
            None
        } else {
            Localities::find(at)?
        };
        let control = ControlArea::ready(at, method)?;
        let command = Buffer::map(control.command()?)?;
        let response = Buffer::map(control.response()?)?;
        let crb = Self {
            layout: Layout {
                control: at,
                localities: localities.is_some(),
                command: command.extent(),
                response: response.extent(),
            },
            command,
            response,
            device,
            control,
            localities,
        };
        info!(
            "tpm: {method} with control area at {:#x}, {}, command buffer {} bytes at {:#x}, response buffer {} bytes at {:#x}",
            at.as_u64(),
            if crb.localities.is_some() {
                "locality 0 held"
            } else {
                "no localities"
            },
            crb.command.size,
            crb.command.at.as_u64(),
            crb.response.size,
            crb.response.at.as_u64(),
        );
        Ok(crb)
    }

    /// Where everything of the TPM is.
    #[must_use]
    pub const fn layout(&self) -> Layout {
        self.layout
    }

    /// Runs one command and returns the TPM's response to it, header and
    /// all.
    ///
    /// The response is whatever the TPM answered, including a response code
    /// that refuses the command: reading the code is the caller's.
    ///
    /// # Errors
    ///
    /// [`TpmError::TooLarge`] for a command the buffer cannot hold,
    /// [`TpmError::Fatal`] if the TPM failed, [`TpmError::Timeout`] if it did
    /// not finish in time, [`TpmError::Response`] if the size its response
    /// gives does not fit the buffer, [`TpmError::StartFailed`] if the ACPI
    /// method rejected the start, and otherwise whatever running the start
    /// method reported. A rejected start is cleared without cancellation;
    /// an accepted command that did not finish is cancelled.
    pub fn execute(&mut self, command: &[u8]) -> Result<Vec<u8>, TpmError> {
        self.command.check(command.len())?;
        self.control.write(Control::Cancel, 0);
        self.command.write(command);
        self.control.write(Control::Start, Invoke::INVOKE.bits());
        let finished = self
            .device
            .as_ref()
            .map_or(Ok(0), |device| {
                device.dsm(START_INTERFACE, START_REVISION, START_FUNCTION)
            })
            .map_err(TpmError::from)
            .and_then(start_result)
            .and_then(|()| {
                wait(COMMAND_TIMEOUT, "finish a command", || {
                    completion(self.control.method, self.control.started(), || {
                        self.control.read(Control::Status)
                    })
                })
            });
        if let Err(error) = finished {
            if matches!(error, TpmError::StartFailed { .. }) {
                self.control.write(Control::Start, 0);
            } else {
                self.control.cancel();
            }
            return Err(error);
        }
        let mut header = [0; HEADER_BYTES];
        self.response.read(&mut header);
        let size = response_size(&header, self.response.size)?;
        let mut response = vec![0; size];
        self.response.read(&mut response);
        Ok(response)
    }

    /// Leaves `command` in the command buffer, without starting it.
    ///
    /// For the last thing done to a TPM before it is given up. The start
    /// method of a TPM started through ACPI is the device's, and whoever
    /// drives the device next can run it again; what that starts is whatever
    /// the command buffer holds.
    ///
    /// # Errors
    ///
    /// [`TpmError::TooLarge`] for a command the buffer cannot hold.
    pub fn park(&mut self, command: &[u8]) -> Result<(), TpmError> {
        self.command.check(command.len())?;
        self.command.write(command);
        Ok(())
    }
}

/// Whether firmware accepted a start: zero means acceptance, not completion.
fn start_result(value: u64) -> Result<(), TpmError> {
    if value == 0 {
        Ok(())
    } else {
        Err(TpmError::StartFailed { value })
    }
}

/// Whether a command is complete, reading the legacy Error field only after
/// observing Start clear. Native CRB can report a fatal status while busy.
fn completion(
    method: StartMethod,
    started: bool,
    status: impl FnOnce() -> u32,
) -> Result<bool, TpmError> {
    if started && method == StartMethod::Acpi {
        return Ok(false);
    }
    check_status(method, status())?;
    Ok(!started)
}

/// Interprets the full legacy Error field or the native CRB fatal-status bit.
fn check_status(method: StartMethod, status: u32) -> Result<(), TpmError> {
    let failed = if method == StartMethod::Acpi {
        status != 0
    } else {
        Status::from_bits_retain(status).contains(Status::FATAL)
    };
    if failed { Err(TpmError::Fatal) } else { Ok(()) }
}

/// The size of a response, out of its header, if it is one the buffer it is
/// in can hold.
///
/// # Errors
///
/// [`TpmError::Response`] if the size is shorter than the header it is in or
/// longer than the buffer.
fn response_size(header: &[u8; HEADER_BYTES], limit: u32) -> Result<usize, TpmError> {
    // After the two bytes of the tag, big-endian as every field of a TPM's is.
    let [_, _, high, upper, lower, low, ..] = *header;
    let size = u32::from_be_bytes([high, upper, lower, low]);
    match usize::try_from(size) {
        Ok(bytes) if bytes >= HEADER_BYTES && size <= limit => Ok(bytes),
        _ => Err(TpmError::Response { size, limit }),
    }
}

/// Waits for `done` to hold, for as long as `timeout`.
///
/// `done` is asked once more after the time is up, so a TPM that finished in
/// the last moment is not reported as late.
///
/// # Errors
///
/// [`TpmError::NoClock`] if there is no clock to time the wait by,
/// [`TpmError::Timeout`] naming `what` if `done` never held, or whatever
/// `done` reported.
fn wait(
    timeout: Duration,
    what: &'static str,
    mut done: impl FnMut() -> Result<bool, TpmError>,
) -> Result<(), TpmError> {
    let started = clock::now().ok_or(TpmError::NoClock)?;
    loop {
        let expired = clock::now().ok_or(TpmError::NoClock)? - started > timeout;
        if done()? {
            return Ok(());
        }
        if expired {
            return Err(TpmError::Timeout { what });
        }
        spin_loop();
    }
}

/// The control area, ready for commands, made idle again when it is dropped.
struct ControlArea {
    window: Window,
    /// Which status format and state handshake the physical TPM uses.
    method: StartMethod,
}

impl ControlArea {
    /// Maps the control area at `at`, interpreting it according to `method`,
    /// and asks a native CRB interface to become ready.
    ///
    /// # Errors
    ///
    /// Whatever mapping reported, or what asking the TPM to become ready did.
    fn ready(at: PhysAddr, method: StartMethod) -> Result<Self, TpmError> {
        let control = Self {
            window: Window::map(at, CONTROL_BYTES)?,
            method,
        };
        if method == StartMethod::Crb {
            control.request(Request::READY, "become ready")?;
        }
        control.check()?;
        Ok(control)
    }

    /// Where the command buffer is and how large, as the TPM says.
    fn command(&self) -> Result<(PhysAddr, u32), TpmError> {
        let at = u64::from(self.read(Control::CommandHigh)) << 32
            | u64::from(self.read(Control::CommandLow));
        buffer(at, self.read(Control::CommandSize))
    }

    /// Where the response buffer is and how large, as the TPM says.
    fn response(&self) -> Result<(PhysAddr, u32), TpmError> {
        let at = u64::from(self.read(Control::ResponseHigh)) << 32
            | u64::from(self.read(Control::ResponseLow));
        buffer(at, self.read(Control::ResponseSize))
    }

    /// Whether the command last started is still running.
    fn started(&self) -> bool {
        Invoke::from_bits_retain(self.read(Control::Start)).contains(Invoke::INVOKE)
    }

    /// Fails if the TPM says it has failed.
    fn check(&self) -> Result<(), TpmError> {
        check_status(self.method, self.read(Control::Status))
    }

    /// Cancels the running command, waits for the TPM to abandon it, and
    /// clears the cancel again, so that the next command is not cancelled
    /// too. Whether the TPM abandons it is not waited on past
    /// [`STATE_TIMEOUT`]: the command was given up on either way.
    fn cancel(&self) {
        self.write(Control::Cancel, Invoke::INVOKE.bits());
        if let Err(error) = wait(STATE_TIMEOUT, "abandon a command", || Ok(!self.started())) {
            warn!("tpm: a cancelled command did not end: {error}");
        }
        self.write(Control::Cancel, 0);
    }

    /// Makes a request and waits for the TPM to clear it, which is how it
    /// says the request was met.
    fn request(&self, request: Request, what: &'static str) -> Result<(), TpmError> {
        self.write(Control::Request, request.bits());
        wait(STATE_TIMEOUT, what, || {
            Ok(!Request::from_bits_retain(self.read(Control::Request)).intersects(request))
        })
    }

    /// Reads a register.
    fn read(&self, register: Control) -> u32 {
        // SAFETY: the window maps the control area's `CONTROL_BYTES` from an
        // address checked to be four-byte aligned, and every register is four
        // bytes at a four-byte offset inside them, which the register layout
        // asserts.
        unsafe { self.window.at::<u32>(register.offset()).read_volatile() }
    }

    /// Writes a register.
    fn write(&self, register: Control, value: u32) {
        // SAFETY: as in `read`. The registers are the TPM's own, which nothing
        // else maps.
        unsafe {
            self.window
                .at::<u32>(register.offset())
                .write_volatile(value);
        }
    }
}

impl Drop for ControlArea {
    fn drop(&mut self) {
        if self.method == StartMethod::Crb
            && let Err(error) = self.request(Request::IDLE, "become idle")
        {
            warn!("tpm: the machine's tpm was left ready: {error}");
        }
    }
}

/// A buffer's address and size as the control area gives them, if it can
/// hold a header.
///
/// # Errors
///
/// [`TpmError::Buffer`] for a buffer too small for a header, or one whose
/// address is not one.
fn buffer(at: u64, size: u32) -> Result<(PhysAddr, u32), TpmError> {
    let large = usize::try_from(size).is_ok_and(|bytes| bytes >= HEADER_BYTES);
    match PhysAddr::try_new(at) {
        Ok(phys) if large && at != 0 => Ok((phys, size)),
        _ => Err(TpmError::Buffer { at, size }),
    }
}

/// Locality 0's registers, held for as long as this value lives.
struct Localities {
    window: Window,
    /// Whether locality 0 was asked for here, and so is given back here: one
    /// firmware left held is left held.
    asked: bool,
}

impl Localities {
    /// Takes locality 0 of a TPM whose control area is at `control`, if the
    /// TPM has locality registers.
    ///
    /// A TPM has them when its control area is where the profile puts it in a
    /// locality's page, and the page begins with the identifier of a command
    /// response buffer. The second test is what keeps a firmware TPM whose
    /// control area happens to be at that offset from being read as one.
    ///
    /// # Errors
    ///
    /// [`TpmError::Timeout`] if locality 0 was not granted, and otherwise
    /// whatever mapping reported.
    fn find(control: PhysAddr) -> Result<Option<Self>, TpmError> {
        if control.as_u64() % LOCALITY_PAGE != CONTROL_IN_PAGE {
            return Ok(None);
        }
        let mut localities = Self {
            window: Window::map(control - CONTROL_IN_PAGE, LOCALITY_BYTES)?,
            asked: false,
        };
        if !Interface::from(localities.read(Locality::Interface)).is_crb() {
            return Ok(None);
        }
        if !localities.held() {
            localities.asked = true;
            localities.write(Locality::Control, LocalityRequest::REQUEST.bits());
            wait(STATE_TIMEOUT, "grant locality 0", || Ok(localities.held()))?;
        }
        Ok(Some(localities))
    }

    /// Whether locality 0 holds the TPM.
    fn held(&self) -> bool {
        LocalityState::from(self.read(Locality::State)).held_by_zero()
    }

    /// Reads a register.
    fn read(&self, register: Locality) -> u32 {
        // SAFETY: the window maps the locality registers' `LOCALITY_BYTES`
        // from the start of a page, and every register is four bytes at a
        // four-byte offset inside them, which the register layout asserts.
        unsafe { self.window.at::<u32>(register.offset()).read_volatile() }
    }

    /// Writes a register.
    fn write(&self, register: Locality, value: u32) {
        // SAFETY: as in `read`. The registers are the TPM's own, which nothing
        // else maps.
        unsafe {
            self.window
                .at::<u32>(register.offset())
                .write_volatile(value);
        }
    }
}

impl Drop for Localities {
    fn drop(&mut self) {
        if self.asked {
            self.write(Locality::Control, LocalityRequest::RELINQUISH.bits());
        }
    }
}

/// One of the TPM's buffers.
struct Buffer {
    window: Window,
    /// Where it is.
    at: PhysAddr,
    /// How many bytes it holds.
    size: u32,
}

impl Buffer {
    /// Maps the buffer the control area gave.
    ///
    /// # Errors
    ///
    /// Whatever mapping reported.
    fn map((at, size): (PhysAddr, u32)) -> Result<Self, TpmError> {
        Ok(Self {
            window: Window::map(at, u64::from(size))?,
            at,
            size,
        })
    }

    /// Where it is and how large.
    const fn extent(&self) -> Extent {
        Extent {
            at: self.at,
            size: self.size,
        }
    }

    /// Fails unless `bytes` fit.
    fn check(&self, bytes: usize) -> Result<(), TpmError> {
        if u32::try_from(bytes).is_ok_and(|bytes| bytes <= self.size) {
            Ok(())
        } else {
            Err(TpmError::TooLarge {
                bytes,
                size: self.size,
            })
        }
    }

    /// Copies `bytes` into the start of the buffer, one byte at a time, so
    /// that every store reaches the TPM in order and before the start
    /// register's.
    fn write(&self, bytes: &[u8]) {
        for (offset, byte) in (0..self.size).zip(bytes) {
            // SAFETY: the window maps the buffer's `size` bytes, and `offset`
            // is below that. The buffer is the TPM's, which nothing else maps.
            unsafe {
                self.window
                    .at::<u8>(u64::from(offset))
                    .write_volatile(*byte);
            }
        }
    }

    /// Copies the start of the buffer into `bytes`, as much of it as there
    /// is.
    fn read(&self, bytes: &mut [u8]) {
        for (offset, byte) in (0..self.size).zip(bytes) {
            // SAFETY: as in `write`.
            *byte = unsafe { self.window.at::<u8>(u64::from(offset)).read_volatile() };
        }
    }
}

/// Physical memory mapped uncached for as long as this value lives.
struct Window {
    /// Where it is mapped.
    virt: VirtAddr,
    /// The mapping, which dropping this gives back.
    mapping: Option<Mapping>,
}

impl Window {
    /// Maps `bytes` from `phys`, uncached, so that every access reaches the
    /// TPM when it is made.
    ///
    /// # Errors
    ///
    /// Whatever mapping reported.
    fn map(phys: PhysAddr, bytes: u64) -> Result<Self, TpmError> {
        // SAFETY: the range is one the TPM2 table or the TPM's own control area
        // names as the TPM's registers or buffers, which nothing else maps for
        // a purpose of its own; uncached is what device registers need, and
        // memory a firmware TPM shares with firmware is read and written as
        // the TPM's driver would.
        let mapping = paging::with(|space| unsafe {
            space.map_physical(phys, bytes, Protection::ReadWrite, CacheType::Uncached)
        })??;
        Ok(Self {
            virt: mapping.addr(),
            mapping: Some(mapping),
        })
    }

    /// A pointer `offset` bytes into the window, for a `T` the caller
    /// guarantees lies inside it.
    fn at<T>(&self, offset: u64) -> *mut T {
        (self.virt + offset).as_mut_ptr()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let Some(mapping) = self.mapping.take() else {
            return;
        };
        // SAFETY: the mapping is this value's alone, and every pointer into it
        // is taken and used inside one of this value's borrows, none of which
        // outlives it.
        match paging::with(|space| unsafe { space.unmap(mapping) }) {
            Ok(Ok(())) => {}
            Ok(Err(error)) | Err(error) => {
                warn!("tpm: a window onto the machine's tpm was not unmapped: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! What is decided without the TPM: the start method's interface, and
    //! which sizes a response and a buffer may have.

    use acpi::StartMethod;

    use super::{
        HEADER_BYTES, START_INTERFACE, buffer, check_status, completion, response_size,
        start_result,
    };
    use crate::TpmError;

    #[test]
    fn the_start_interface_is_laid_out_as_acpi_lays_out_a_uuid() {
        // `ToUUID("6BBF6CAB-5463-4714-B7CD-F0203C0368D4")`: the first three
        // fields little-endian, the last two as written.
        assert_eq!(
            START_INTERFACE.to_bytes(),
            [
                0xAB, 0x6C, 0xBF, 0x6B, 0x63, 0x54, 0x14, 0x47, 0xB7, 0xCD, 0xF0, 0x20, 0x3C, 0x03,
                0x68, 0xD4
            ]
        );
    }

    #[test]
    fn only_zero_accepts_an_acpi_start() {
        assert_eq!(start_result(0), Ok(()));
        for value in [1, 2, u64::MAX] {
            assert_eq!(start_result(value), Err(TpmError::StartFailed { value }));
        }
    }

    #[test]
    fn the_legacy_error_is_not_a_crb_status_bitfield() {
        assert_eq!(check_status(StartMethod::Acpi, 0), Ok(()));
        for bit in 0..u32::BITS {
            assert_eq!(
                check_status(StartMethod::Acpi, 1 << bit),
                Err(TpmError::Fatal)
            );
        }
        for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
            for status in [0, 2, 0x8000_0000] {
                assert_eq!(check_status(method, status), Ok(()));
            }
            for status in [1, 3, u32::MAX] {
                assert_eq!(check_status(method, status), Err(TpmError::Fatal));
            }
        }
    }

    #[test]
    fn a_running_legacy_command_does_not_read_the_error_field() {
        assert_eq!(
            completion(StartMethod::Acpi, true, || {
                panic!("legacy Error is valid only after Start clears")
            }),
            Ok(false)
        );
        assert_eq!(completion(StartMethod::Acpi, false, || 0), Ok(true));
        assert_eq!(
            completion(StartMethod::Acpi, false, || 2),
            Err(TpmError::Fatal)
        );
    }

    #[test]
    fn crb_fatal_status_is_visible_before_and_after_completion() {
        for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
            for started in [false, true] {
                assert_eq!(completion(method, started, || 0), Ok(!started));
                assert_eq!(completion(method, started, || 2), Ok(!started));
                assert_eq!(completion(method, started, || 1), Err(TpmError::Fatal));
            }
        }
    }

    /// A response header giving `size`.
    fn header(size: u32) -> [u8; HEADER_BYTES] {
        let mut header = [0; HEADER_BYTES];
        header[..2].copy_from_slice(&0x8001_u16.to_be_bytes());
        header[2..6].copy_from_slice(&size.to_be_bytes());
        header
    }

    #[test]
    fn a_response_is_between_its_header_and_its_buffer() {
        assert_eq!(response_size(&header(10), 4096).ok(), Some(10));
        assert_eq!(response_size(&header(4096), 4096).ok(), Some(4096));
        assert_eq!(
            response_size(&header(9), 4096),
            Err(TpmError::Response {
                size: 9,
                limit: 4096
            })
        );
        assert_eq!(
            response_size(&header(4097), 4096),
            Err(TpmError::Response {
                size: 4097,
                limit: 4096
            })
        );
    }

    #[test]
    fn a_buffer_holds_at_least_a_header_somewhere() {
        assert!(buffer(0xFED4_0080, 0xF80).is_ok());
        assert_eq!(
            buffer(0xFED4_0080, 9),
            Err(TpmError::Buffer {
                at: 0xFED4_0080,
                size: 9
            })
        );
        assert_eq!(
            buffer(0, 0xF80),
            Err(TpmError::Buffer { at: 0, size: 0xF80 })
        );
        assert_eq!(
            buffer(1 << 63, 0xF80),
            Err(TpmError::Buffer {
                at: 1 << 63,
                size: 0xF80
            })
        );
    }
}
