// SPDX-License-Identifier: BSD-3-Clause
//! Select on the formatted number, preserving rounding and visible zeros.
use super::*;

type Select = unsafe extern "C" fn(Ptr, Ptr, *mut u16, i32, Status) -> i32;
bindings! {
    open:unsafe extern "C" fn(Text,i32,Status)->Ptr=>"uplrules_openForType",
    close:Close=>"uplrules_close",
    keywords:unsafe extern "C" fn(Ptr,Status)->Ptr=>"uplrules_getKeywords",
    next:unsafe extern "C" fn(Ptr,*mut i32,Status)->Text=>"uenum_next",
    close_enum:Close=>"uenum_close",
    select:Select=>"uplrules_selectFormatted",range:Select=>"uplrules_selectForRange"
}

pub(in super::super) struct Plural(Owned);
impl Plural {
    pub(in super::super) fn new(locale: &str, ordinal: bool) -> Option<(Self, String)> {
        const ORDER: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];
        let api = api()?;
        let mut status = 0;
        let locale = CString::new(locale).ok()?;
        let mut present = [false; 6];
        // SAFETY: borrowed ASCII keywords are consumed before advancing
        // the enumeration. Both owners stay live for the entire traversal.
        unsafe {
            let rules = Owned::new(
                (api.open)(locale.as_ptr(), ordinal.into(), &mut status),
                api.close,
                status,
            )?;
            let keys = Owned::new(
                (api.keywords)(rules.ptr(), &mut status),
                api.close_enum,
                status,
            )?;
            loop {
                let mut len = 0;
                let ptr = (api.next)(keys.ptr(), &mut len, &mut status);
                if status > 0 {
                    return None;
                }
                if ptr.is_null() {
                    break;
                }
                if !(1..=5).contains(&len) {
                    return None;
                }
                let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize);
                let index = ORDER.iter().position(|s| s.as_bytes() == bytes)?;
                present[index] = true;
            }
            let names: Vec<_> = ORDER
                .into_iter()
                .zip(present)
                .filter_map(|(s, ok)| ok.then_some(s))
                .collect();
            Some((Self(rules), names.join(",")))
        }
    }
    pub(in super::super) fn select(
        &self,
        number: &Number,
        a: &Input,
        b: Option<&Input>,
    ) -> Option<String> {
        if b.is_none() && !a.value.is_finite() {
            return Some("other".into());
        }
        let result = number.format(a, b)?;
        let api = api()?;
        let select = if b.is_some() { api.range } else { api.select };
        // SAFETY: select matches the result type chosen in Number::format.
        // buffer supplies writable UTF-16 storage of the advertised size.
        buffer(|out, len, status| unsafe { select(self.0.ptr(), result.ptr(), out, len, status) })
            .ok()
    }
}
