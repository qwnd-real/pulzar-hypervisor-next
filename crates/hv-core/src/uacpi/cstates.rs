//! The machine's idle states, read out of its namespace.
//!
//! Two places in the namespace describe a processor's idle states, and an
//! operating system may use either: `_CST` beneath the processor, and the
//! processor block a `Processor` object names, whose two level registers the
//! fixed description gives latencies for. Every processor's are read — the
//! `Processor` objects older firmware declares and the `ACPI0007` devices that
//! replace them — and each state is kept once.
//!
//! Read once, during bring-up, because nothing after it evaluates bytecode. A
//! `_CST` firmware changes while the guest runs is one the guest evaluates
//! again and the hypervisor does not; the states it offers then are entered
//! through the same registers, which are the machine's and were described
//! here.

use core::{ffi::c_void, ptr, slice};

use acpi::Levels;
use idle::{Cstate, Cstates, Depth};
use log::warn;
use uacpi_sys::{Status, raw};

/// Every idle state the namespace describes for the machine's processors,
/// with the processor blocks' levels judged by `levels`, the fixed
/// description's latencies for them, where the machine has one.
///
/// Only once the namespace is built and initialized, on the boot processor.
pub(super) fn read(levels: Option<Levels>) -> Cstates {
    let mut found = Found {
        states: Cstates::new(),
        levels,
    };
    let user = (&raw mut found).cast::<c_void>();
    // SAFETY: the namespace is built and initialized, which is when this is
    // called, and nothing else evaluates it meanwhile; the callback is this
    // module's and reads `user` as the `Found` it is, which lives past the
    // walk and is reached through nothing else while it runs.
    let walked = Status::new(unsafe {
        raw::uacpi_namespace_for_each_child(
            raw::uacpi_namespace_root(),
            Some(processor_object),
            None,
            raw::UACPI_OBJECT_PROCESSOR_BIT,
            raw::UACPI_MAX_DEPTH_ANY,
            user,
        )
    });
    if let Err(status) = walked.ok() {
        warn!("core: uacpi could not walk the processor objects: {status}");
    }
    // SAFETY: as above, for the devices identified as processors.
    let walked = Status::new(unsafe {
        raw::uacpi_find_devices(PROCESSOR_DEVICE.as_ptr(), Some(processor_device), user)
    });
    if let Err(status) = walked.ok() {
        warn!("core: uacpi could not walk the processor devices: {status}");
    }
    found.states
}

/// What the walk has found so far.
struct Found {
    states: Cstates,
    levels: Option<Levels>,
}

impl Found {
    /// Adds the states `_CST` beneath `node` describes, if it has one.
    fn listed(&mut self, node: *mut raw::uacpi_namespace_node) {
        let mut returned = ptr::null_mut();
        // SAFETY: `node` is the node the walk is visiting, alive for as long
        // as the walk is; the name is resolved beneath it alone, and
        // `returned` is storage for one object pointer.
        let status = Status::new(unsafe {
            raw::uacpi_eval_simple_package(node, CST.as_ptr(), &raw mut returned)
        });
        if status == Status::NOT_FOUND {
            return;
        }
        let Some(returned) = status.ok().ok().and_then(|()| Object::own(returned)) else {
            warn!("core: uacpi could not evaluate a processor's _CST: {status}");
            return;
        };
        // The count first, and then one package per state.
        for entry in returned.package().iter().skip(1) {
            match state(*entry) {
                Some(Ok(state)) => self.states.insert(state),
                Some(Err(malformed)) => warn!("core: a _CST state is unusable: {malformed}"),
                None => warn!("core: a _CST state is not a package of its four values"),
            }
        }
    }

    /// Adds the states the processor block of the processor object at `node`
    /// offers, if it has a block.
    fn blocked(&mut self, node: *mut raw::uacpi_namespace_node) {
        let Some(levels) = self.levels else {
            return;
        };
        let mut evaluated = ptr::null_mut();
        // SAFETY: as for `listed`; with no name the node itself is evaluated,
        // which for a processor object is a copy of the object.
        let status =
            Status::new(unsafe { raw::uacpi_eval_simple(node, ptr::null(), &raw mut evaluated) });
        let Some(evaluated) = status.ok().ok().and_then(|()| Object::own(evaluated)) else {
            warn!("core: uacpi could not evaluate a processor object: {status}");
            return;
        };
        let mut info = raw::uacpi_processor_info {
            id: 0,
            block_address: 0,
            block_length: 0,
        };
        // SAFETY: the object is the processor object just evaluated, held
        // until the end of this function, and `info` is storage for the
        // information.
        let status = Status::new(unsafe {
            raw::uacpi_object_get_processor_info(evaluated.0, &raw mut info)
        });
        if let Err(status) = status.ok() {
            warn!("core: uacpi could not describe a processor object: {status}");
            return;
        }
        for (depth, latency) in [(Depth::C2, levels.level_2), (Depth::C3, levels.level_3)] {
            if let Some(state) =
                Cstate::legacy(info.block_address, info.block_length, depth, latency)
            {
                self.states.insert(state);
            }
        }
    }
}

/// The state one `_CST` package at `entry` describes, or `None` where it is
/// not a package of a buffer and three integers.
fn state(entry: *mut raw::uacpi_object) -> Option<Result<Cstate, idle::Malformed>> {
    let fields = package(entry)?;
    let [register, kind, latency, power] = fields else {
        return None;
    };
    Some(Cstate::from_cst(
        buffer(*register)?,
        integer(*kind)?,
        integer(*latency)?,
        integer(*power)?,
    ))
}

/// Visits one processor object: its `_CST`, and its processor block.
///
/// # Safety
///
/// Called by uACPI's namespace walk, with `user` the `Found` [`read`] passed
/// it and `node` the node it is visiting.
unsafe extern "C" fn processor_object(
    user: *mut c_void,
    node: *mut raw::uacpi_namespace_node,
    _: raw::uacpi_u32,
) -> raw::uacpi_iteration_decision {
    // SAFETY: `read` passes its own `Found`, alive and reached through nothing
    // else for the length of the walk.
    let found = unsafe { &mut *user.cast::<Found>() };
    found.listed(node);
    found.blocked(node);
    raw::UACPI_ITERATION_DECISION_CONTINUE
}

/// Visits one processor device: its `_CST`. A device has no processor block.
///
/// # Safety
///
/// As [`processor_object`].
unsafe extern "C" fn processor_device(
    user: *mut c_void,
    node: *mut raw::uacpi_namespace_node,
    _: raw::uacpi_u32,
) -> raw::uacpi_iteration_decision {
    // SAFETY: as for `processor_object`.
    let found = unsafe { &mut *user.cast::<Found>() };
    found.listed(node);
    raw::UACPI_ITERATION_DECISION_CONTINUE
}

/// An object uACPI handed back, given back to it when dropped.
struct Object(*mut raw::uacpi_object);

impl Object {
    /// Takes over `object`, which uACPI returned with a reference held for the
    /// caller — or `None` for a null pointer.
    fn own(object: *mut raw::uacpi_object) -> Option<Self> {
        (!object.is_null()).then_some(Self(object))
    }

    /// The objects the package holds, or nothing where it is not a package.
    fn package(&self) -> &[*mut raw::uacpi_object] {
        package(self.0).unwrap_or_default()
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: the reference was the caller's to give back, and this is the
        // one place it is given back.
        unsafe { raw::uacpi_object_unref(self.0) };
    }
}

/// The objects the package `object` holds, for as long as whatever holds it
/// does — or `None` where it is not a package.
fn package<'a>(object: *mut raw::uacpi_object) -> Option<&'a [*mut raw::uacpi_object]> {
    let mut array = raw::uacpi_object_array {
        objects: ptr::null_mut(),
        count: 0,
    };
    // SAFETY: `object` is one uACPI handed out and is held by the caller, and
    // `array` is storage for the view.
    let status = Status::new(unsafe { raw::uacpi_object_get_package(object, &raw mut array) });
    status.ok().ok()?;
    if array.objects.is_null() {
        return Some(&[]);
    }
    // SAFETY: uACPI describes the package's own array of `count` objects,
    // which lives as long as the package, held by the caller for `'a`.
    Some(unsafe { slice::from_raw_parts(array.objects, array.count) })
}

/// The integer `object` is, or `None` where it is not one.
fn integer(object: *mut raw::uacpi_object) -> Option<u64> {
    let mut value = 0;
    // SAFETY: `object` is one of a package the caller holds, and `value` is
    // storage for one integer.
    let status = Status::new(unsafe { raw::uacpi_object_get_integer(object, &raw mut value) });
    status.ok().ok().map(|()| value)
}

/// The bytes the buffer `object` holds, for as long as whatever holds it does
/// — or `None` where it is not a buffer.
fn buffer<'a>(object: *mut raw::uacpi_object) -> Option<&'a [u8]> {
    let mut view = raw::uacpi_data_view {
        __bindgen_anon_1: raw::uacpi_data_view__bindgen_ty_1 {
            const_bytes: ptr::null(),
        },
        length: 0,
    };
    // SAFETY: `object` is one of a package the caller holds, and `view` is
    // storage for the view.
    let status = Status::new(unsafe { raw::uacpi_object_get_buffer(object, &raw mut view) });
    status.ok().ok()?;
    // SAFETY: the union's members are pointers of the same width and the
    // buffer's is a byte pointer.
    let bytes = unsafe { view.__bindgen_anon_1.const_bytes };
    if bytes.is_null() {
        return Some(&[]);
    }
    // SAFETY: uACPI describes the buffer's own `length` bytes, which live as
    // long as the buffer, held by the caller for `'a`.
    Some(unsafe { slice::from_raw_parts(bytes, view.length) })
}

/// The name of the object that lists a processor's idle states.
const CST: &core::ffi::CStr = c"_CST";

/// The hardware identifier a processor device declares.
const PROCESSOR_DEVICE: &core::ffi::CStr = c"ACPI0007";
