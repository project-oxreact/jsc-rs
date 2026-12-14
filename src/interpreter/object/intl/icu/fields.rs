// SPDX-License-Identifier: BSD-3-Clause
//! The formatted value borrows its owning result. Copy and partition the
//! UTF-16 while that result lives. Group separators nest inside integer spans.
use super::*;
use crate::intl_number_format::{Part, PartType, RangePart, RangeSource};

bindings! {
    string:unsafe extern "C" fn(Ptr,*mut i32,Status)->*const u16=>"ufmtval_getString",
    position:OpenResult=>"ucfpos_open",close:Close=>"ucfpos_close",
    next:unsafe extern "C" fn(Ptr,Ptr,Status)->i8=>"ufmtval_nextPosition",
    category:unsafe extern "C" fn(Ptr,Status)->i32=>"ucfpos_getCategory",
    field:unsafe extern "C" fn(Ptr,Status)->i32=>"ucfpos_getField",
    indexes:unsafe extern "C" fn(Ptr,*mut i32,*mut i32,Status)->()=>"ucfpos_getIndexes"
}

fn kind(field: i32, value: f64, unit: bool) -> PartType {
    use PartType::*;
    match field {
        0 if value.is_nan() => Nan,
        0 if value.is_infinite() => Infinity,
        0 => Integer,
        1 => Fraction,
        2 => Decimal,
        3 => ExponentSeparator,
        4 => ExponentMinusSign,
        5 => ExponentInteger,
        6 => Group,
        7 => Currency,
        8 if !unit => PercentSign,
        8 | 11 => Unit,
        10 if value.is_sign_negative() => MinusSign,
        10 => PlusSign,
        12 => Compact,
        13 => ApproximatelySign,
        _ => Literal,
    }
}

// SAFETY: view must be the accessor matching result's concrete ICU type.
pub(super) unsafe fn parts(
    result: &Owned,
    view: View,
    values: [f64; 2],
    unit: bool,
) -> Option<Vec<RangePart>> {
    let api = api()?;
    let mut status = 0;
    let mut len = 0;
    // SAFETY: result owns the borrowed text, and position is private to this
    // call. All pointers to local out parameters remain valid for each call.
    unsafe {
        let value = view(result.ptr(), &mut status);
        if status > 0 || value.is_null() {
            return None;
        }
        let text = (api.string)(value, &mut len, &mut status);
        if status > 0 || text.is_null() || len as usize > super::super::HOST_STRING_LIMIT {
            return None;
        }
        let text = std::slice::from_raw_parts(text, len as usize);
        let position = Owned::new((api.position)(&mut status), api.close, status)?;
        let mut fields = vec![-1; text.len()];
        let mut sources = vec![RangeSource::Shared; text.len()];
        while (api.next)(value, position.ptr(), &mut status) != 0 {
            let cat = (api.category)(position.ptr(), &mut status);
            let field = (api.field)(position.ptr(), &mut status);
            let (mut a, mut b) = (0, 0);
            (api.indexes)(position.ptr(), &mut a, &mut b, &mut status);
            if status > 0 {
                return None;
            }
            let span = a as usize..b as usize;
            match cat {
                2 => {
                    for slot in fields.get_mut(span)? {
                        if field != 0 || *slot < 0 {
                            *slot = field
                        }
                    }
                }
                0x1002 => sources.get_mut(span)?.fill(if field == 0 {
                    RangeSource::StartRange
                } else {
                    RangeSource::EndRange
                }),
                _ => {}
            }
        }
        if status > 0 {
            return None;
        }
        let mut out = Vec::new();
        let mut start = 0;
        while start < text.len() {
            let mut end = start + 1;
            while end < text.len() && fields[end] == fields[start] {
                end += 1;
            }
            let source = sources[start];
            let n = values[usize::from(source != RangeSource::StartRange)];
            let part = Part {
                kind: kind(fields[start], n, unit),
                value: String::from_utf16(&text[start..end]).ok()?,
            };
            out.push(RangePart { part, source });
            start = end;
        }
        Some(out)
    }
}
