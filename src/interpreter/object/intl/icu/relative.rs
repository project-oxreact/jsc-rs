// SPDX-License-Identifier: BSD-3-Clause
//! URelativeDateTimeFormatter with the same decimal attributes and standalone
//! capitalization context as the pinned IntlRelativeTimeFormat.cpp.
use super::*;
use crate::intl_number_format::Part;

type Format = unsafe extern "C" fn(Ptr, f64, i32, Ptr, Status);
bindings! {
    decimal:unsafe extern "C" fn(i32,*const u16,i32,Text,Ptr,Status)->Ptr=>"unum_open",
    close_decimal:Close=>"unum_close",
    set:unsafe extern "C" fn(Ptr,i32,i32)->()=>"unum_setAttribute",
    open:unsafe extern "C" fn(Text,Ptr,i32,i32,Status)->Ptr=>"ureldatefmt_open",
    close:Close=>"ureldatefmt_close",
    result:OpenResult=>"ureldatefmt_openResult", drop_result:Close=>"ureldatefmt_closeResult",
    numeric:Format=>"ureldatefmt_formatNumericToResult", auto:Format=>"ureldatefmt_formatToResult",
    view:View=>"ureldatefmt_resultAsValue"
}
pub(in super::super) struct Relative(Owned);
impl Relative {
    pub(in super::super) fn new(locale: &crate::intl::ResolvedLocale, style: &str) -> Option<Self> {
        let api = api()?;
        let locale = data_locale(locale)?;
        let style = match style {
            "long" => 0,
            "short" => 1,
            "narrow" => 2,
            _ => return None,
        };
        let mut status = 0;
        // SAFETY: locale lives through both opens. ureldatefmt_open takes
        // ownership of the decimal handle, including on error.
        unsafe {
            let decimal = Owned::new(
                (api.decimal)(
                    1,
                    std::ptr::null(),
                    0,
                    locale.as_ptr(),
                    std::ptr::null_mut(),
                    &mut status,
                ),
                api.close_decimal,
                status,
            )?;
            // Integer and fraction limits, grouping enabled, primary,
            // secondary and minimum group sizes chosen by the locale.
            for (key, value) in [(4, 1), (7, 0), (6, 3), (1, 1), (10, -2), (15, -2), (22, -2)] {
                (api.set)(decimal.ptr(), key, value)
            }
            let decimal = std::mem::ManuallyDrop::new(decimal);
            Owned::new(
                (api.open)(locale.as_ptr(), decimal.ptr(), style, 0x104, &mut status),
                api.close,
                status,
            )
            .map(Self)
        }
    }

    pub(in super::super) fn parts(
        &self,
        value: f64,
        unit: &str,
        numeric: bool,
    ) -> Option<Vec<Part>> {
        let unit = [
            "year", "quarter", "month", "week", "day", "hour", "minute", "second",
        ]
        .iter()
        .position(|s| *s == unit)?;
        let api = api()?;
        let mut status = 0;
        let format = if numeric { api.numeric } else { api.auto };
        // SAFETY: the result belongs exclusively to this call and is viewed
        // only through ureldatefmt_resultAsValue while both handles live.
        unsafe {
            let result = Owned::new((api.result)(&mut status), api.drop_result, status)?;
            format(self.0.ptr(), value, unit as i32, result.ptr(), &mut status);
            if status > 0 {
                return None;
            }
            Some(
                fields::parts(&result, api.view, [value.abs(); 2], false)?
                    .into_iter()
                    .map(|p| p.part)
                    .collect(),
            )
        }
    }
}
