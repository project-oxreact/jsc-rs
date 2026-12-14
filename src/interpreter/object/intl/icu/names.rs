// SPDX-License-Identifier: BSD-3-Clause
//! unicode/uldnames.h, unicode/ucurr.h and unicode/udatpg.h.
use super::*;
type Name = unsafe extern "C" fn(Ptr, Text, *mut u16, i32, Status) -> i32;
bindings! {
    open:unsafe extern "C" fn(Text,*const i32,i32,Status)->Ptr=>"uldn_openForContext",
    close:Close=>"uldn_close",
    locale:Name=>"uldn_localeDisplayName",
    region:Name=>"uldn_regionDisplayName",
    script:Name=>"uldn_scriptDisplayName",
    keyword:unsafe extern "C" fn(Ptr,Text,Text,*mut u16,i32,Status)->i32=>"uldn_keyValueDisplayName",
    currency:unsafe extern "C" fn(*const u16,Text,i32,*mut i8,*mut i32,Status)->*const u16=>"ucurr_getName",
    generator:unsafe extern "C" fn(Text,Status)->Ptr=>"udatpg_open",
    close_generator:Close=>"udatpg_close",
    field:unsafe extern "C" fn(Ptr,i32,i32,*mut u16,i32,Status)->i32=>"udatpg_getFieldDisplayName",
}
pub(in super::super) struct Display {
    api: &'static Api,
    handle: Owned,
    locale: CString,
    style: i32,
    kind: &'static str,
}
impl Display {
    pub(in super::super) fn new(
        locale: &str,
        kind: &'static str,
        style: &str,
        dialect: bool,
    ) -> Option<Self> {
        let api = api()?;
        let locale = CString::new(locale).ok()?;
        let style = match style {
            "long" => 0,
            "short" => 1,
            _ => 2,
        };
        let mut status = 0;
        // UDisplayContext: dialect, standalone, length, no substitution.
        let contexts = [
            i32::from(kind != "language" || dialect),
            0x104,
            0x200 + i32::from(style != 0),
            0x301,
        ];
        // SAFETY: locale is terminated, contexts has four UDisplayContext
        // values, each open uses a matching destructor even on failure.
        let handle = unsafe {
            if kind == "dateTimeField" {
                Owned::new(
                    (api.generator)(locale.as_ptr(), &mut status),
                    api.close_generator,
                    status,
                )?
            } else {
                Owned::new(
                    (api.open)(locale.as_ptr(), contexts.as_ptr(), 4, &mut status),
                    api.close,
                    status,
                )?
            }
        };
        Some(Self {
            api,
            handle,
            locale,
            style,
            kind,
        })
    }

    pub(in super::super) fn find(&self, code: &str) -> Result<Option<String>, i32> {
        let api = self.api;
        let handle = self.handle.ptr();
        if self.kind == "currency" {
            let input: Vec<_> = code.encode_utf16().chain([0]).collect();
            let mut len = 0;
            let mut status = 0;
            let mut choice = 0;
            let style = [1, 0, 2][self.style as usize];
            // SAFETY: three-letter currency plus NUL, valid locale and out
            // pointers. The result is static or aliases input until copied.
            let text = unsafe {
                (api.currency)(
                    input.as_ptr(),
                    self.locale.as_ptr(),
                    style,
                    &mut choice,
                    &mut len,
                    &mut status,
                )
            };
            if status > 0 || text.is_null() || len < 0 {
                return Err(status);
            }
            if status == -127 && text == input.as_ptr() {
                return Ok(None);
            }
            // SAFETY: ICU reports len readable UTF-16 units on success.
            let units = unsafe { std::slice::from_raw_parts(text, len as usize) };
            return String::from_utf16(units).map(Some).map_err(|_| 10);
        }
        let code = match (self.kind, code) {
            ("calendar", "gregory") => "gregorian",
            ("calendar", "ethioaa") => "ethiopic-amete-alem",
            (_, v) => v,
        };
        if self.kind == "dateTimeField" {
            let field = match code {
                "era" => 0,
                "year" => 1,
                "quarter" => 2,
                "month" => 3,
                "weekOfYear" => 4,
                "weekday" => 6,
                "day" => 9,
                "dayPeriod" => 10,
                "hour" => 11,
                "minute" => 12,
                "second" => 13,
                "timeZoneName" => 15,
                _ => return Err(1),
            };
            // SAFETY: handle is a generator, buffer supplies capacity in units.
            return Ok(buffer(|p, n, s| unsafe {
                (api.field)(handle, field, self.style, p, n, s)
            })
            .ok());
        }
        let code = CString::new(code).map_err(|_| 1)?;
        // SAFETY: the display handle stays live, all strings are terminated
        // and the callback writes no more than n UTF-16 units.
        let result = buffer(|p, n, s| unsafe {
            let f = match self.kind {
                "region" => api.region,
                "script" => api.script,
                "calendar" => {
                    return (api.keyword)(handle, c"calendar".as_ptr(), code.as_ptr(), p, n, s);
                }
                _ => api.locale,
            };
            f(handle, code.as_ptr(), p, n, s)
        });
        match result {
            Ok(text) => Ok(Some(text)),
            Err(1) => Ok(None),
            Err(e) => Err(e),
        }
    }
}
