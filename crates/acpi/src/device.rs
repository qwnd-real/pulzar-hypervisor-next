//! A device in the machine's ACPI namespace, and asking it to run one of its
//! methods.
//!
//! Some hardware is only fully described by bytecode: a device whose start or
//! reset is a method firmware wrote, rather than a register a table names. The
//! namespace is where those methods are, and uACPI's interpreter is what runs
//! them, so this module is the narrow way in: find a device by identifier, and
//! evaluate its device-specific method.
//!
//! # What must already be true
//!
//! The namespace has to be loaded, which the host arranges at the end of
//! bring-up and which may have failed. Before then, or without it, every call
//! here reports uACPI's refusal rather than finding nothing.
//!
//! Running bytecode reaches the platform's registers through the host, and the
//! host maps what is outside the direct map under the address-space lock. So no
//! caller may hold that lock across a call here.

use core::{
    ffi::{CStr, c_void},
    ptr::{self, NonNull},
};

use uacpi_sys::{Status, raw};
use uefi_raw::Guid;

use crate::AcpiError;

/// The name of the device-specific method, in every device that has one.
const DSM: &CStr = c"_DSM";

/// A device found in the namespace.
///
/// The node is uACPI's, and stays valid for as long as the namespace does,
/// which is as long as the hypervisor runs: nothing in pulzar unloads a
/// definition block.
#[derive(Debug)]
pub struct Device {
    node: NonNull<raw::uacpi_namespace_node>,
}

impl Device {
    /// The first device present whose hardware or compatible identifier is
    /// `id`, if there is one.
    ///
    /// # Errors
    ///
    /// [`AcpiError::Uacpi`] if uACPI refused to search, which it does unless
    /// the namespace is loaded.
    pub fn find(id: &CStr) -> Result<Option<Self>, AcpiError> {
        let mut found: *mut raw::uacpi_namespace_node = ptr::null_mut();
        // SAFETY: `id` is a terminated string that outlives the call, and
        // `first` writes the one node it is given through `user`, which points
        // at `found` for the whole of the search.
        Status::new(unsafe {
            raw::uacpi_find_devices(id.as_ptr(), Some(first), (&raw mut found).cast())
        })
        .ok()
        .map_err(|status| AcpiError::Uacpi { status })?;
        Ok(NonNull::new(found).map(|node| Self { node }))
    }

    /// Evaluates the device's device-specific method for `function` of
    /// revision `revision` of the interface `uuid`, passing no arguments of
    /// the function's own.
    ///
    /// The interface is named by a UUID laid out as ACPI's `ToUUID` lays it
    /// out, which is the layout of a UEFI GUID. Returns the integer result of
    /// a function whose interface specifies one; a non-integer return is
    /// refused rather than mistaken for successful acceptance.
    ///
    /// # Errors
    ///
    /// [`AcpiError::Uacpi`] if an argument could not be made, the device has
    /// no such method, running it failed, or it did not return an integer.
    pub fn dsm(&self, uuid: Guid, revision: u64, function: u64) -> Result<u64, AcpiError> {
        let uuid = uuid.to_bytes();
        let arguments = [
            Object::buffer(&uuid)?,
            Object::integer(revision)?,
            Object::integer(function)?,
            Object::package()?,
        ];
        let mut objects = arguments.each_ref().map(|argument| argument.0.as_ptr());
        let array = raw::uacpi_object_array {
            objects: objects.as_mut_ptr(),
            count: objects.len(),
        };
        let mut returned = ptr::null_mut();
        // SAFETY: the node is a live device of the namespace, the name is a
        // terminated string, and the array names four objects this function
        // holds a reference to until after the call. uACPI writes at most one
        // object reference to `returned`, which becomes this function's to give
        // back.
        let status = Status::new(unsafe {
            raw::uacpi_eval(
                self.node.as_ptr(),
                DSM.as_ptr(),
                &raw const array,
                &raw mut returned,
            )
        });
        let returned = NonNull::new(returned).map(Object);
        status.ok().map_err(|status| AcpiError::Uacpi { status })?;
        let returned = returned.ok_or(AcpiError::Uacpi {
            status: Status::INVALID_ARGUMENT,
        })?;
        let mut integer = 0;
        // SAFETY: the returned object owns a reference for the whole call,
        // and the interpreter writes one integer into this function's storage.
        Status::new(unsafe {
            raw::uacpi_object_get_integer(returned.0.as_ptr(), &raw mut integer)
        })
        .ok()
        .map_err(|status| AcpiError::Uacpi { status })?;
        Ok(integer)
    }
}

/// A reference to one of uACPI's objects, given back when it is dropped.
struct Object(NonNull<raw::uacpi_object>);

impl Object {
    /// An integer object holding `value`.
    fn integer(value: u64) -> Result<Self, AcpiError> {
        // SAFETY: creating an object takes nothing but the value.
        Self::made(unsafe { raw::uacpi_object_create_integer(value) })
    }

    /// A buffer object holding a copy of `bytes`.
    fn buffer(bytes: &[u8]) -> Result<Self, AcpiError> {
        let view = raw::uacpi_data_view {
            __bindgen_anon_1: raw::uacpi_data_view__bindgen_ty_1 {
                const_bytes: bytes.as_ptr(),
            },
            length: bytes.len(),
        };
        // SAFETY: the view names `bytes`, which outlive the call, and uACPI
        // copies them rather than keeping the view.
        Self::made(unsafe { raw::uacpi_object_create_buffer(view) })
    }

    /// An empty package object.
    fn package() -> Result<Self, AcpiError> {
        let empty = raw::uacpi_object_array {
            objects: ptr::null_mut(),
            count: 0,
        };
        // SAFETY: an empty array names no objects, so nothing is read through
        // its null pointer.
        Self::made(unsafe { raw::uacpi_object_create_package(empty) })
    }

    /// Takes an object uACPI just made, which it reports as null when it had
    /// no memory for it.
    fn made(object: *mut raw::uacpi_object) -> Result<Self, AcpiError> {
        NonNull::new(object).map(Self).ok_or(AcpiError::Uacpi {
            status: Status::OUT_OF_MEMORY,
        })
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: the object holds one reference this value owns, and this is
        // the only place it is given back.
        unsafe { raw::uacpi_object_unref(self.0.as_ptr()) };
    }
}

/// Keeps the first device a search finds, and ends the search there.
///
/// # Safety
///
/// `user` must point at storage for one node.
unsafe extern "C" fn first(
    user: *mut c_void,
    node: *mut raw::uacpi_namespace_node,
    _depth: u32,
) -> raw::uacpi_iteration_decision {
    // SAFETY: `Device::find` passes its own node's storage as `user`.
    unsafe { user.cast::<*mut raw::uacpi_namespace_node>().write(node) };
    raw::UACPI_ITERATION_DECISION_BREAK
}
