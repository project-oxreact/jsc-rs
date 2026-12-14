// SPDX-License-Identifier: BSD-3-Clause
//! Versioned ICU C bindings for the live service implementations. Resolved
//! symbols are process resident, handles are owned by a single realm and
//! temporary results are never shared between calls.
#![allow(unsafe_code, reason = "Versioned ICU C ABI")]
use crate::date_zone::icu::{open_library, symbol};
use std::ffi::{CString, c_char, c_void};
use std::ptr::NonNull;
use std::sync::OnceLock;

type Ptr = *mut c_void;
type Text = *const c_char;
type Status = *mut i32;
type Close = unsafe extern "C" fn(Ptr);

macro_rules! bindings {
    ($($field:ident : $ty:ty => $name:literal),+ $(,)?) => {
        struct Api { $($field:$ty,)+ }
        fn api()->Option<&'static Api>{
            static API:OnceLock<Option<Api>>=OnceLock::new();
            fn load()->Result<Api,String>{
                let (lib,version)=open_library()?;
                Ok(Api { $($field:symbol(lib,$name,version)?,)+ })
            }
            API.get_or_init(||load().ok()).as_ref()
        }
    };
}

struct Owned {
    ptr: NonNull<c_void>,
    close: Close,
}
impl Owned {
    // SAFETY: callers must pair the owned output with its matching close.
    unsafe fn new(ptr: Ptr, close: Close, status: i32) -> Option<Self> {
        let value = Self {
            ptr: NonNull::new(ptr)?,
            close,
        };
        (status <= 0).then_some(value)
    }
    fn ptr(&self) -> Ptr {
        self.ptr.as_ptr()
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: unique ownership, acquired with the matching destructor.
        unsafe { (self.close)(self.ptr()) }
    }
}

fn buffer(mut fill: impl FnMut(*mut u16, i32, Status) -> i32) -> Result<String, i32> {
    let mut text = vec![0u16; 64];
    loop {
        let mut status = 0;
        let len = fill(text.as_mut_ptr(), text.len() as i32, &mut status);
        if status == 15 && len > text.len() as i32 && len as usize <= super::HOST_STRING_LIMIT {
            text.resize(len as usize, 0);
            continue;
        }
        if status > 0 || len < 0 || len as usize > text.len() {
            return Err(status);
        }
        return String::from_utf16(&text[..len as usize]).map_err(|_| 10);
    }
}

mod names;
pub(super) use names::Display;

type OpenResult = unsafe extern "C" fn(Status) -> Ptr;
type View = unsafe extern "C" fn(Ptr, Status) -> Ptr;
mod fields;
mod relative;
pub(super) use relative::Relative;

fn data_locale(locale: &crate::intl::ResolvedLocale) -> Option<CString> {
    let system = &locale.extensions.first()?.1;
    CString::new(format!("{}-u-nu-{system}", locale.data_locale)).ok()
}
mod numeric;
mod plural;
mod skeleton;
pub(super) use numeric::{Input, Number};
pub(super) use plural::Plural;
