//! Moving bytes between the caller and the guest's memory, and translating the
//! addresses of it, for the hypercalls that exist to do that.
//!
//! These are the hypercalls a debugger makes thousands of times, so everything
//! in the way of the bytes is out of the way. They travel in registers: no
//! header is written to the caller's buffer and no walk of it precedes the
//! copy. A transfer is cut into pieces that each lie in one page on both
//! sides, so that every piece costs one translation of its source and one of
//! its sink and no address is walked twice. The pieces are copied through a
//! buffer on the stack, sized for the call: a call for a few bytes does not
//! pay for clearing a page of it.
//!
//! # Where a transfer stops
//!
//! At the first piece that cannot be moved, with the bytes before it moved. The
//! call is served if any were, and only one that moved none says why. Bytes of
//! a piece that did not move are not counted even if some of them were written:
//! the count is a prefix the caller can rely on.
//!
//! # What is not checked
//!
//! The pages the caller's tables map are the caller's to read and write, so the
//! caller's own buffer is accessed as the caller's code would access it. The
//! memory named is not: it is read and patched wherever it is mapped, whatever
//! the mapping lets the guest do, because inspecting what the guest could not
//! see is the purpose. What stays is the line between the guest's memory and
//! the hypervisor's: a page the hypervisor hides from the guest is not
//! written, unless the image trusts its guest with the machine.

use hypercall::{Answer, Command, MemoryRequest, MemorySpace, Reply, Status};
use memory::{GuestPhysical, Linear, MemoryError, NestedTables, Viewed, Written};
use partition::{Addressing, Partition, Space};
use vcpu::Vcpu;
use x86_64::PhysAddr;

/// The size of a page, which pieces never cross on either side.
const PAGE_BYTES: usize = 0x1000;

/// The same as a count of bytes of guest memory.
const PAGE: u64 = PAGE_BYTES as u64;

/// The buffer a call of this many bytes or fewer is copied through.
const SMALL: usize = 256;

/// Serves one memory command.
///
/// Every outcome is a [`Reply`]: nothing here stops the guest.
#[inline]
pub(crate) fn serve(
    vcpu: &Vcpu,
    partition: &Partition,
    tables: Option<NestedTables>,
    request: &MemoryRequest,
) -> Reply {
    let (Ok(own), Ok(target)) = (
        partition.memory_in(Space::Running, tables),
        partition.memory_in(space(request.space), tables),
    ) else {
        return reply(Status::Denied, 0, 0);
    };
    // An empty transfer still obeys space authorization, but cannot fetch,
    // store or translate anything. Do not capture live PKRU or construct
    // linear views for a request with no memory access.
    if empty_transfer(request.command, request.length) {
        return reply(Status::Ok, 0, 0);
    }
    if request.command == Command::TRANSLATE_GVA {
        return translated(vcpu, target, request);
    }
    transfer(vcpu, own, target, request)
}

/// Keeps faultable addressing and page-walk scratch off no-access replies.
#[inline(never)]
fn translated(vcpu: &Vcpu, target: Viewed<'_>, request: &MemoryRequest) -> Reply {
    let addressing = Addressing::from_vcpu(vcpu);
    let walked = Linear::new(
        target,
        if request.root == 0 {
            addressing
        } else {
            addressing.with_root(request.root)
        },
    );
    translate(&walked, request.target)
}

/// Keeps page-sized staging and transfer scratch off no-access and translation
/// replies. The views have already passed the same space authorization.
#[inline(never)]
fn transfer(vcpu: &Vcpu, own: Viewed<'_>, target: Viewed<'_>, request: &MemoryRequest) -> Reply {
    let addressing = Addressing::from_vcpu(vcpu);
    let caller = Linear::new(own, addressing);
    // Zero names the caller's own tables, which `addressing` already is.
    let walked = Linear::new(
        target,
        if request.root == 0 {
            addressing
        } else {
            addressing.with_root(request.root)
        },
    );
    let length = request.length;
    let (source, sink) = (request.target, request.buffer);
    match request.command {
        Command::READ_GPA => moved(
            length,
            (source, sink),
            |at, into| target.read(physical(at)?, into),
            |at, from| caller.store(at, from),
        ),
        Command::READ_GVA => moved(
            length,
            (source, sink),
            |at, into| walked.inspect(at, into),
            |at, from| caller.store(at, from),
        ),
        Command::WRITE_GPA => moved(
            length,
            (sink, source),
            |at, into| caller.read(at, into),
            |at, from| target.write_piecewise(physical(at)?, from),
        ),
        Command::WRITE_GVA => moved(
            length,
            (sink, source),
            |at, into| caller.read(at, into),
            |at, from| walked.patch(at, from),
        ),
        // The decoder hands over the five commands above and no others.
        _ => reply(Status::UnknownCommand, 0, 0),
    }
}

/// Only transfer commands have a no-access zero-length completion.
const fn empty_transfer(command: Command, length: u64) -> bool {
    length == 0
        && matches!(
            command,
            Command::READ_GPA | Command::READ_GVA | Command::WRITE_GPA | Command::WRITE_GVA
        )
}

/// The space the partition knows a call's space by.
const fn space(space: MemorySpace) -> Space {
    match space {
        MemorySpace::Own => Space::Running,
        MemorySpace::Guest => Space::Guest,
        MemorySpace::Host => Space::Host,
    }
}

/// Answers a translation: where the address is, and for how long the same
/// mapping goes on.
fn translate(walked: &Linear<'_, Viewed<'_>>, address: u64) -> Reply {
    match walked.locate(address) {
        Ok((physical, span)) => reply(Status::Ok, physical.as_u64(), span),
        Err(_) => reply(Status::Unreachable, 0, 0),
    }
}

/// Moves `length` bytes from `from` to `to`, through `load` and `store`, which
/// read and write the memory each of the two addresses is in.
fn moved(
    length: u64,
    addresses: (u64, u64),
    load: impl FnMut(u64, &mut [u8]) -> Result<(), MemoryError>,
    store: impl FnMut(u64, &[u8]) -> Result<Written, MemoryError>,
) -> Reply {
    let (status, done) = if length <= SMALL as u64 {
        copy::<SMALL>(length, addresses, load, store)
    } else {
        copy::<PAGE_BYTES>(length, addresses, load, store)
    };
    reply(status, done, 0)
}

/// The pieces of a transfer, through a buffer of `N` bytes.
fn copy<const N: usize>(
    length: u64,
    (from, to): (u64, u64),
    mut load: impl FnMut(u64, &mut [u8]) -> Result<(), MemoryError>,
    mut store: impl FnMut(u64, &[u8]) -> Result<Written, MemoryError>,
) -> (Status, u64) {
    let mut buffer = [0; N];
    let mut done = 0;
    while done < length {
        let (source, sink) = (from.wrapping_add(done), to.wrapping_add(done));
        // Less than a page, and at most `N` however the buffer was sized.
        let piece = usize::try_from((length - done).min(room(source)).min(room(sink)))
            .map_or(N, |piece| piece.min(N));
        let bytes = &mut buffer[..piece];
        let stopped = match load(source, bytes) {
            Err(error) => Some(refusal(error)),
            Ok(()) => match store(sink, bytes) {
                Ok(Written::Committed) => None,
                Ok(Written::Discarded) => Some(Status::Unwritable),
                Err(error) => Some(refusal(error)),
            },
        };
        if let Some(status) = stopped {
            // A transfer that moved something is served.
            return (if done == 0 { status } else { Status::Ok }, done);
        }
        done += bytes.len() as u64;
    }
    (Status::Ok, done)
}

/// How many bytes from `address` to the end of its page.
const fn room(address: u64) -> u64 {
    PAGE - (address & (PAGE - 1))
}

/// Why a piece could not be moved, as the caller is told.
const fn refusal(error: MemoryError) -> Status {
    match error {
        MemoryError::PartialWrite { .. } => Status::Faulted,
        _ => Status::Unreachable,
    }
}

/// A physical address of the guest's, or the error a range off the end of
/// them is.
fn physical(address: u64) -> Result<PhysAddr, MemoryError> {
    PhysAddr::try_new(address).map_err(|_| MemoryError::Range {
        gpa: address,
        bytes: 1,
    })
}

/// A reply of `status`, with the two words a memory command answers in.
const fn reply(status: Status, value: u64, extent: u64) -> Reply {
    Reply {
        answer: Answer::Status(status),
        value,
        extent,
    }
}

#[cfg(test)]
mod tests {
    //! How a transfer is cut and where it stops.

    use hypercall::{Command, Status};
    use memory::{MemoryError, Written};

    use super::{PAGE, PAGE_BYTES, copy, empty_transfer, room};

    #[test]
    fn only_zero_length_transfers_skip_address_capture() {
        for command in [
            Command::READ_GPA,
            Command::READ_GVA,
            Command::WRITE_GPA,
            Command::WRITE_GVA,
        ] {
            assert!(empty_transfer(command, 0));
            for length in [1, PAGE, u64::MAX] {
                assert!(!empty_transfer(command, length));
            }
        }
        for command in [Command::TRANSLATE_GVA, Command::APIC_DUMP] {
            assert!(!empty_transfer(command, 0));
        }
    }

    #[test]
    fn a_piece_ends_at_the_nearer_page_boundary_of_the_two_sides() {
        assert_eq!(room(0), PAGE);
        assert_eq!(room(PAGE - 1), 1);
        assert_eq!(room(PAGE + 8), PAGE - 8);
    }

    /// How many pieces a test transfer is recorded in.
    const RECORDED: usize = 16;

    /// A transfer from memory that is `readable` bytes long into a sink that
    /// takes whatever it is given, with the sink's address and length of each
    /// piece recorded.
    fn run(
        length: u64,
        readable: u64,
        from: u64,
        to: u64,
    ) -> (Status, u64, [(u64, usize); RECORDED], usize) {
        let mut pieces = [(0, 0); RECORDED];
        let mut count = 0;
        let (status, done) = copy::<PAGE_BYTES>(
            length,
            (from, to),
            |at, into| {
                if at - from + into.len() as u64 > readable {
                    return Err(MemoryError::Untranslated { linear: at });
                }
                into.fill(0xA5);
                Ok(())
            },
            |at, bytes| {
                pieces[count] = (at, bytes.len());
                count += 1;
                Ok(Written::Committed)
            },
        );
        (status, done, pieces, count)
    }

    #[test]
    fn every_byte_is_moved_in_pieces_that_cross_no_page_on_either_side() {
        let (status, done, pieces, count) = run(3 * PAGE, u64::MAX, 0x10_0100, 0x20_0f00);
        assert_eq!((status, done), (Status::Ok, 3 * PAGE));
        let pieces = &pieces[..count];
        assert_eq!(
            pieces.iter().map(|piece| piece.1 as u64).sum::<u64>(),
            3 * PAGE
        );
        for &(sink, length) in pieces {
            assert!(length as u64 <= room(sink));
        }
        // 0x100 left in the sink's page, then up to the source's next boundary.
        assert_eq!(pieces[0].1, 0x100);
        assert_eq!(pieces[1].1, 0xE00);
    }

    #[test]
    fn a_transfer_that_reaches_a_hole_reports_what_came_before_it() {
        let (status, done, ..) = run(3 * PAGE, PAGE + 0x80, 0x1000, 0x5000);
        assert_eq!((status, done), (Status::Ok, PAGE));
    }

    #[test]
    fn a_transfer_that_cannot_move_its_first_byte_says_why() {
        let (status, done, _, count) = run(64, 0, 0x1000, 0x5000);
        assert_eq!((status, done, count), (Status::Unreachable, 0, 0));
    }

    #[test]
    fn a_sink_that_refuses_stops_the_transfer_where_it_did() {
        let mut taken = 0;
        let (status, done) = copy::<PAGE_BYTES>(
            2 * PAGE,
            (0, 0),
            |_, _| Ok(()),
            |_, bytes| {
                taken += 1;
                if taken == 1 {
                    assert_eq!(bytes.len() as u64, PAGE);
                    Ok(Written::Committed)
                } else {
                    Ok(Written::Discarded)
                }
            },
        );
        assert_eq!((status, done), (Status::Ok, PAGE));
        let (status, done) =
            copy::<PAGE_BYTES>(8, (0, 0), |_, _| Ok(()), |_, _| Ok(Written::Discarded));
        assert_eq!((status, done), (Status::Unwritable, 0));
        let (status, done) = copy::<PAGE_BYTES>(
            8,
            (0, 0),
            |_, _| Ok(()),
            |_, _| Err(MemoryError::PartialWrite { completed: 3 }),
        );
        assert_eq!((status, done), (Status::Faulted, 0));
    }

    #[test]
    fn nothing_to_move_is_served_without_touching_either_side() {
        let (status, done) =
            copy::<PAGE_BYTES>(0, (1, 2), |_, _| panic!("loaded"), |_, _| panic!("stored"));
        assert_eq!((status, done), (Status::Ok, 0));
    }
}
