// SPDX-License-Identifier: BSD-3-Clause
//! Decimal and binary ICU input paths, including exact BigInt and string
//! endpoints. Only immutable formatters are cached, never their results.
use super::*;
use crate::intl_number_format::*;
use std::borrow::Cow;

bindings! {
    open:unsafe extern "C" fn(*const u16,i32,Text,Status)->Ptr=>"unumf_openForSkeletonAndLocale",
    close:Close=>"unumf_close",
    result:OpenResult=>"unumf_openResult",drop_result:Close=>"unumf_closeResult",
    view:View=>"unumf_resultAsValue",
    double:unsafe extern "C" fn(Ptr,f64,Ptr,Status)->()=>"unumf_formatDouble",
    decimal:unsafe extern "C" fn(Ptr,Text,i32,Ptr,Status)->()=>"unumf_formatDecimal",
    range:unsafe extern "C" fn(*const u16,i32,i32,i32,Text,Ptr,Status)->Ptr=>"unumrf_openForSkeletonWithCollapseAndIdentityFallback",
    close_range:Close=>"unumrf_close",
    range_result:OpenResult=>"unumrf_openResult",drop_range:Close=>"unumrf_closeResult",
    range_view:View=>"unumrf_resultAsValue",
    doubles:unsafe extern "C" fn(Ptr,f64,f64,Ptr,Status)->()=>"unumrf_formatDoubleRange",
    decimals:unsafe extern "C" fn(Ptr,Text,i32,Text,i32,Ptr,Status)->()=>"unumrf_formatDecimalRange"
}

pub(in super::super) struct Input {
    // For exact decimals only the sign is needed to partition fields.
    pub(in super::super) value: f64,
    decimal: Option<String>,
}
impl Input {
    pub(in super::super) fn new(input: NumberInput<'_>) -> Option<Self> {
        let decimal = match input {
            NumberInput::Number(value) => {
                return Some(Self {
                    value,
                    decimal: None,
                });
            }
            NumberInput::BigIntDecimal(s)
                if s.trim_start_matches('-').len() <= MAX_INPUT_DIGITS =>
            {
                s.to_owned()
            }
            NumberInput::ExactDecimal {
                negative,
                digits,
                exponent,
            } if digits.len() <= MAX_INPUT_DIGITS
                && exponent.unsigned_abs() <= MAX_ABS_EXPONENT as u32 =>
            {
                let sign = if negative { "-" } else { "" };
                format!("{sign}{digits}e{exponent}")
            }
            _ => return None,
        };
        Some(Self {
            value: if decimal.starts_with('-') { -1. } else { 1. },
            decimal: Some(decimal),
        })
    }
    fn text(&self) -> Cow<'_, str> {
        if let Some(text) = &self.decimal {
            Cow::Borrowed(text)
        } else if self.value == 0. && self.value.is_sign_negative() {
            Cow::Borrowed("-0")
        } else {
            Cow::Owned(crate::number_format::to_string(self.value))
        }
    }
}

pub(in super::super) struct Number {
    single: Owned,
    range: Owned,
    unit: bool,
}
impl Number {
    pub(in super::super) fn new(
        locale: &crate::intl::ResolvedLocale,
        r: &ResolvedNumberFormat,
        plural: bool,
    ) -> Option<Self> {
        let api = api()?;
        let locale = if plural {
            CString::new(locale.data_locale.as_str()).ok()?
        } else {
            data_locale(locale)?
        };
        // Plural selection must always see both endpoints, even when
        // rounding makes them identical. Ordinary ranges may collapse.
        let (pattern, collapse, identity) = if plural {
            (skeleton::digits(r), 1, 3)
        } else {
            (skeleton::number(r), 0, 2)
        };
        let s: Vec<_> = pattern.encode_utf16().collect();
        let mut status = 0;
        // SAFETY: ICU copies both input buffers and returns newly owned handles.
        unsafe {
            let single = Owned::new(
                (api.open)(s.as_ptr(), s.len() as i32, locale.as_ptr(), &mut status),
                api.close,
                status,
            )?;
            let range = Owned::new(
                (api.range)(
                    s.as_ptr(),
                    s.len() as i32,
                    collapse,
                    identity,
                    locale.as_ptr(),
                    std::ptr::null_mut(),
                    &mut status,
                ),
                api.close_range,
                status,
            )?;
            Some(Self {
                single,
                range,
                unit: r.style == Style::Unit,
            })
        }
    }

    pub(super) fn format(&self, a: &Input, b: Option<&Input>) -> Option<Owned> {
        let api = api()?;
        let mut status = 0;
        // SAFETY: all decimal buffers are length-delimited ASCII, bounded
        // above by the engine's digit and exponent limits. Each ICU call
        // writes to a fresh result matching the formatter type.
        unsafe {
            let result = if let Some(b) = b {
                let out = Owned::new((api.range_result)(&mut status), api.drop_range, status)?;
                if a.decimal.is_none() && b.decimal.is_none() {
                    (api.doubles)(self.range.ptr(), a.value, b.value, out.ptr(), &mut status)
                } else {
                    let (a, b) = (a.text(), b.text());
                    (api.decimals)(
                        self.range.ptr(),
                        a.as_ptr().cast(),
                        a.len() as i32,
                        b.as_ptr().cast(),
                        b.len() as i32,
                        out.ptr(),
                        &mut status,
                    )
                }
                out
            } else {
                let out = Owned::new((api.result)(&mut status), api.drop_result, status)?;
                if let Some(s) = &a.decimal {
                    (api.decimal)(
                        self.single.ptr(),
                        s.as_ptr().cast(),
                        s.len() as i32,
                        out.ptr(),
                        &mut status,
                    )
                } else {
                    (api.double)(self.single.ptr(), a.value, out.ptr(), &mut status)
                }
                out
            };
            (status <= 0).then_some(result)
        }
    }

    pub(in super::super) fn parts(&self, a: &Input, b: Option<&Input>) -> Option<Vec<RangePart>> {
        let api = api()?;
        let result = self.format(a, b)?;
        let view = if b.is_some() {
            api.range_view
        } else {
            api.view
        };
        // SAFETY: format chooses its result type on the same discriminator.
        unsafe { fields::parts(&result, view, [a.value, b.unwrap_or(a).value], self.unit) }
    }
}
