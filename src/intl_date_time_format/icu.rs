// SPDX-License-Identifier: BSD-3-Clause
//! Runtime ICU bindings from unicode/{udat,udatpg,ucal,ufieldpositer}.h.
//! Handles belong to one formatter, never cross threads, and are closed
//! before dropping the owning formatter. The library is process resident.
#![allow(unsafe_code)]
use super::{Options, Part};
use crate::date_zone::icu::{open_library, symbol};
use std::ffi::{CString, c_char, c_void};
use std::ptr::NonNull;
use std::sync::OnceLock;

type Ptr = *mut c_void;
type Close = unsafe extern "C" fn(Ptr);
type Status = *mut i32;

struct Api {
    interval: unsafe extern "C" fn(*const c_char, *const u16, i32, *const u16, i32, Status) -> Ptr,
    close_interval: unsafe extern "C" fn(Ptr),
    result: unsafe extern "C" fn(Status) -> Ptr,
    close_result: unsafe extern "C" fn(Ptr),
    range: unsafe extern "C" fn(Ptr, f64, f64, Ptr, Status),
    range_cal: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr, Status),
    clone_calendar: unsafe extern "C" fn(Ptr, Status) -> Ptr,
    close_calendar: unsafe extern "C" fn(Ptr),
    set_ms: unsafe extern "C" fn(Ptr, f64, Status),
    get: unsafe extern "C" fn(Ptr, i32, Status) -> i32,
    view: unsafe extern "C" fn(Ptr, Status) -> Ptr,
    string: unsafe extern "C" fn(Ptr, *mut i32, Status) -> *const u16,
    position: unsafe extern "C" fn(Status) -> Ptr,
    close_position: unsafe extern "C" fn(Ptr),
    advance: unsafe extern "C" fn(Ptr, Ptr, Status) -> i8,
    category: unsafe extern "C" fn(Ptr, Status) -> i32,
    field: unsafe extern "C" fn(Ptr, Status) -> i32,
    indexes: unsafe extern "C" fn(Ptr, *mut i32, *mut i32, Status),

    open: unsafe extern "C" fn(
        i32,
        i32,
        *const c_char,
        *const u16,
        i32,
        *const u16,
        i32,
        Status,
    ) -> Ptr,
    close: Close,
    calendar: unsafe extern "C" fn(Ptr) -> Ptr,
    change: unsafe extern "C" fn(Ptr, f64, Status),
    pattern: unsafe extern "C" fn(Ptr, i8, *mut u16, i32, Status) -> i32,
    generator: unsafe extern "C" fn(*const c_char, Status) -> Ptr,
    close_generator: Close,
    best: unsafe extern "C" fn(Ptr, *const u16, i32, i32, *mut u16, i32, Status) -> i32,
    skeleton: unsafe extern "C" fn(Ptr, *const u16, i32, *mut u16, i32, Status) -> i32,
    format: unsafe extern "C" fn(Ptr, f64, *mut u16, i32, Ptr, Status) -> i32,
    fields: unsafe extern "C" fn(Status) -> Ptr,
    close_fields: Close,
    next: unsafe extern "C" fn(Ptr, *mut i32, *mut i32) -> i32,
}

fn load() -> Result<Api, String> {
    let (lib, v) = open_library()?;
    Ok(Api {
        interval: symbol(lib, "udtitvfmt_open", v)?,
        close_interval: symbol(lib, "udtitvfmt_close", v)?,
        result: symbol(lib, "udtitvfmt_openResult", v)?,
        close_result: symbol(lib, "udtitvfmt_closeResult", v)?,
        range: symbol(lib, "udtitvfmt_formatToResult", v)?,
        range_cal: symbol(lib, "udtitvfmt_formatCalendarToResult", v)?,
        clone_calendar: symbol(lib, "ucal_clone", v)?,
        close_calendar: symbol(lib, "ucal_close", v)?,
        set_ms: symbol(lib, "ucal_setMillis", v)?,
        get: symbol(lib, "ucal_get", v)?,
        view: symbol(lib, "udtitvfmt_resultAsValue", v)?,
        string: symbol(lib, "ufmtval_getString", v)?,
        position: symbol(lib, "ucfpos_open", v)?,
        close_position: symbol(lib, "ucfpos_close", v)?,
        advance: symbol(lib, "ufmtval_nextPosition", v)?,
        category: symbol(lib, "ucfpos_getCategory", v)?,
        field: symbol(lib, "ucfpos_getField", v)?,
        indexes: symbol(lib, "ucfpos_getIndexes", v)?,

        open: symbol(lib, "udat_open", v)?,
        close: symbol(lib, "udat_close", v)?,
        calendar: symbol(lib, "udat_getCalendar", v)?,
        change: symbol(lib, "ucal_setGregorianChange", v)?,
        pattern: symbol(lib, "udat_toPattern", v)?,
        generator: symbol(lib, "udatpg_open", v)?,
        close_generator: symbol(lib, "udatpg_close", v)?,
        best: symbol(lib, "udatpg_getBestPatternWithOptions", v)?,
        skeleton: symbol(lib, "udatpg_getSkeleton", v)?,
        format: symbol(lib, "udat_formatForFields", v)?,
        fields: symbol(lib, "ufieldpositer_open", v)?,
        close_fields: symbol(lib, "ufieldpositer_close", v)?,
        next: symbol(lib, "ufieldpositer_next", v)?,
    })
}

#[derive(Debug)]
struct Owned(NonNull<c_void>, Close);
impl Owned {
    fn new(ptr: Ptr, close: Close, status: i32) -> Option<Self> {
        let handle = Self(NonNull::new(ptr)?, close);
        (status <= 0).then_some(handle)
    }
    fn ptr(&self) -> Ptr {
        self.0.as_ptr()
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: each successful open is paired with its own close exactly once.
        unsafe { (self.1)(self.ptr()) }
    }
}

// Patterns and text are bounded by ICU's data and the finite field set.
// Reject an overflow rather than consuming truncated text.
fn buffer(call: impl FnOnce(*mut u16, i32, Status) -> i32) -> Option<Vec<u16>> {
    let mut text = [0; 1024];
    let mut status = 0;
    let n = call(text.as_mut_ptr(), text.len() as i32, &mut status);
    if status > 0 {
        return None;
    }
    Some(text.get(..usize::try_from(n).ok()?)?.to_vec())
}

#[derive(Debug)]
pub(super) struct Format {
    date: Owned,
    interval: std::cell::OnceCell<Owned>,
    locale: String,
    zone: Vec<u16>,
    pattern: Vec<u16>,
}

fn api() -> Option<&'static Api> {
    static DATA: OnceLock<Result<Api, String>> = OnceLock::new();
    DATA.get_or_init(load).as_ref().ok()
}

impl Format {
    pub(super) fn new(
        locale: String,
        zone: &str,
        o: Options,
        cycle: Option<&str>,
        projection: Option<super::temporal::Kind>,
    ) -> Option<(Self, String)> {
        let f = api()?;
        let id = CString::new(locale.as_str()).ok()?;
        let zone = if zone.starts_with(['+', '-']) {
            format!("GMT{zone}")
        } else {
            zone.to_owned()
        };
        let zone: Vec<u16> = zone.encode_utf16().collect();
        let open = |time, date, pattern: &[u16]| {
            let mut status = 0;
            let (ptr, len) = if pattern.is_empty() {
                (std::ptr::null(), -1)
            } else {
                (pattern.as_ptr(), pattern.len() as i32)
            };
            // SAFETY: id is NUL terminated. zone and the optional pattern
            // are live for the call with their exact UTF-16 lengths.
            let raw = unsafe {
                (f.open)(
                    time,
                    date,
                    id.as_ptr(),
                    zone.as_ptr(),
                    zone.len() as i32,
                    ptr,
                    len,
                    &mut status,
                )
            };
            Owned::new(raw, f.close, status)
        };
        let best = |skeleton: &[u16]| {
            let mut status = 0;
            // SAFETY: id is a live C string; the generator is uniquely owned.
            let gen_ptr = unsafe { (f.generator)(id.as_ptr(), &mut status) };
            let generator = Owned::new(gen_ptr, f.close_generator, status)?;
            // SAFETY: all lengths count UTF-16 units. 1 << 11 is
            // UDATPG_MATCH_HOUR_FIELD_LENGTH. The output is bounded by buffer.
            buffer(|out, n, s| unsafe {
                (f.best)(
                    generator.ptr(),
                    skeleton.as_ptr(),
                    skeleton.len() as i32,
                    1 << 11,
                    out,
                    n,
                    s,
                )
            })
        };
        let mut pattern = if o.date_style.is_some() || o.time_style.is_some() {
            let style = |s| match s {
                Some("full") => 0,
                Some("long") => 1,
                Some("medium") => 2,
                Some("short") => 3,
                _ => -1,
            };
            let initial = open(style(o.time_style), style(o.date_style), &[])?;
            // SAFETY: live formatter; buffer supplies the output slice and status.
            let mut pattern =
                buffer(|out, n, s| unsafe { (f.pattern)(initial.ptr(), 0, out, n, s) })?;
            if let Some(want) = o.hour12.or_else(|| cycle.map(super::is_twelve)) {
                let mut skel = skeleton(&pattern)?;
                let mut changed = false;
                for c in &mut skel {
                    if let Some(hc) = super::cycle_of(char::from_u32((*c).into())?)
                        && super::is_twelve(hc) != want
                    {
                        *c = if want { b'h' } else { b'H' } as u16;
                        changed = true;
                    }
                }
                if changed {
                    pattern = best(&skel)?;
                }
            }
            if let Some(kind) = projection {
                let mut fields = skeleton(&pattern)?;
                let count = fields.len();
                fields.retain(|&field| kind.allows(field));
                if fields.len() != count {
                    pattern = best(&fields)?;
                }
            }
            pattern
        } else {
            best(&o.skeleton(cycle).encode_utf16().collect::<Vec<_>>())?
        };
        if let Some(cycle) = cycle {
            let mut quoted = false;
            for c in &mut pattern {
                if *c == 39 {
                    quoted = !quoted;
                }
                if !quoted
                    && char::from_u32((*c).into())
                        .and_then(super::cycle_of)
                        .is_some()
                {
                    *c = match cycle {
                        "h11" => b'K',
                        "h12" => b'h',
                        "h24" => b'k',
                        _ => b'H',
                    } as u16;
                }
            }
        }
        let date = open(-2, -2, &pattern)?;
        // SAFETY: this freshly created formatter owns its calendar and has
        // no other users. Non-Gregorian calendars may reject the change.
        unsafe {
            let cal = (f.calendar)(date.ptr());
            if !cal.is_null() {
                (f.change)(cal, crate::calendar::MIN_ECMASCRIPT_TIME, &mut 0);
            }
        }
        let text = String::from_utf16(&pattern).ok()?;
        Some((
            Self {
                date,
                interval: std::cell::OnceCell::new(),
                locale,
                zone,
                pattern,
            },
            text,
        ))
    }

    fn calendar_at(&self, ms: f64) -> Option<Owned> {
        let f = api()?;
        let mut status = 0;
        // SAFETY: the date owns the source calendar. The independent clone
        // lives until dropped by Owned and is mutated only by this call.
        unsafe {
            let source = (f.calendar)(self.date.ptr());
            if source.is_null() {
                return None;
            }
            let cal = Owned::new(
                (f.clone_calendar)(source, &mut status),
                f.close_calendar,
                status,
            )?;
            (f.set_ms)(cal.ptr(), ms, &mut status);
            (status <= 0).then_some(cal)
        }
    }

    pub(super) fn year_at(&self, ms: f64) -> Option<i32> {
        let cal = self.calendar_at(ms)?;
        let mut status = 0;
        // SAFETY: cal is a live clone and 1 is UCAL_YEAR.
        let year = unsafe { (api()?.get)(cal.ptr(), 1, &mut status) };
        (status <= 0).then_some(year)
    }

    fn interval(&self, hc: Option<&str>) -> Option<&Owned> {
        if let Some(interval) = self.interval.get() {
            return Some(interval);
        }
        let f = api()?;
        let locale = match hc {
            Some(hc) if self.locale.contains("-u-") => format!("{}-hc-{hc}", self.locale),
            Some(hc) => format!("{}-u-hc-{hc}", self.locale),
            None => self.locale.clone(),
        };
        let id = CString::new(locale).ok()?;
        let skel = skeleton(&self.pattern)?;
        let mut status = 0;
        // SAFETY: id is NUL terminated and the two UTF-16 inputs live for
        // this call with exact lengths. The formatter owns copies.
        let ptr = unsafe {
            (f.interval)(
                id.as_ptr(),
                skel.as_ptr(),
                skel.len() as i32,
                self.zone.as_ptr(),
                self.zone.len() as i32,
                &mut status,
            )
        };
        self.interval
            .set(Owned::new(ptr, f.close_interval, status)?)
            .ok()?;
        self.interval.get()
    }

    pub(super) fn range(&self, start: f64, end: f64, hc: Option<&str>) -> Option<Vec<Part>> {
        let f = api()?;
        let interval = self.interval(hc)?;
        let mut status = 0;
        // SAFETY: writable status and matching destructor for each handle.
        let result = Owned::new(unsafe { (f.result)(&mut status) }, f.close_result, status)?;
        // SAFETY: interval is live and result is uniquely owned. Dates
        // before the reform use proleptic clones of our date calendar.
        unsafe {
            if start >= -12_219_206_400_000. {
                (f.range)(interval.ptr(), start, end, result.ptr(), &mut status);
            } else {
                let from = self.calendar_at(start)?;
                let to = self.calendar_at(end)?;
                (f.range_cal)(
                    interval.ptr(),
                    from.ptr(),
                    to.ptr(),
                    result.ptr(),
                    &mut status,
                );
            }
        }
        if status > 0 {
            return None;
        }
        // SAFETY: view and text borrow the unchanged result until partition
        // copies them. ICU supplies the length in UChars.
        let view = unsafe { (f.view)(result.ptr(), &mut status) };
        if view.is_null() || status > 0 {
            return None;
        }
        let mut len = 0;
        // SAFETY: view borrows result and both outputs are writable.
        let raw = unsafe { (f.string)(view, &mut len, &mut status) };
        if raw.is_null() || status > 0 || !(0..=4096).contains(&len) {
            return None;
        }
        // SAFETY: result owns the contiguous UTF-16 buffer of len units.
        let text = unsafe { std::slice::from_raw_parts(raw, len as usize) };
        // SAFETY: each position has its own live owner.
        let pos = Owned::new(
            unsafe { (f.position)(&mut status) },
            f.close_position,
            status,
        )?;
        let mut spans = Vec::new();
        let mut sources = Vec::new();
        for _ in 0..256 {
            // SAFETY: view, position and status stay valid throughout the iteration.
            if unsafe { (f.advance)(view, pos.ptr(), &mut status) } == 0 {
                if status > 0 {
                    return None;
                }
                if sources.is_empty() {
                    return self.parts(start);
                }
                return partition(text, spans, &sources);
            }
            let (mut a, mut b) = (0, 0);
            // SAFETY: position has advanced to a field, all outputs are live.
            let (category, field) = unsafe {
                (f.indexes)(pos.ptr(), &mut a, &mut b, &mut status);
                (
                    (f.category)(pos.ptr(), &mut status),
                    (f.field)(pos.ptr(), &mut status),
                )
            };
            if status > 0 || a < 0 || b < a || b > len {
                return None;
            }
            match category {
                1 => spans.push((a as usize, b as usize, field)),
                0x1005 => sources.push((
                    a as usize,
                    b as usize,
                    if field == 0 { "startRange" } else { "endRange" },
                )),
                _ => {}
            }
        }
        None
    }

    pub(super) fn parts(&self, ms: f64) -> Option<Vec<Part>> {
        let f = api()?;
        let mut status = 0;
        // SAFETY: status is writable and the iterator is closed by Owned.
        let fields = Owned::new(unsafe { (f.fields)(&mut status) }, f.close_fields, status)?;
        // SAFETY: formatter and iterator are live; buffer supplies writable
        // storage of exactly n units and an initialized UErrorCode.
        let text = buffer(|out, n, s| unsafe {
            (f.format)(self.date.ptr(), ms, out, n, fields.ptr(), s)
        })?;
        let mut spans = Vec::new();
        for _ in 0..128 {
            let (mut start, mut end) = (0, 0);
            // SAFETY: the iterator belongs to this call; both outputs are writable.
            let field = unsafe { (f.next)(fields.ptr(), &mut start, &mut end) };
            if field < 0 {
                return partition(&text, spans, &[]);
            }
            spans.push((start as usize, end as usize, field));
        }
        None
    }
}
fn skeleton(pattern: &[u16]) -> Option<Vec<u16>> {
    let f = api()?;
    // SAFETY: ICU allows a null generator for this stateless operation.
    // Input and output lengths correspond to live UTF-16 slices.
    buffer(|out, n, s| unsafe {
        (f.skeleton)(
            std::ptr::null_mut(),
            pattern.as_ptr(),
            pattern.len() as i32,
            out,
            n,
            s,
        )
    })
}

fn partition(
    text: &[u16],
    spans: Vec<(usize, usize, i32)>,
    sources: &[(usize, usize, &'static str)],
) -> Option<Vec<Part>> {
    let mut result = Vec::new();
    let mut push = |start, end, kind| -> Option<()> {
        let value = String::from_utf16(text.get(start..end)?)
            .ok()?
            .replace(['\u{202f}', '\u{2009}'], " ");
        let source = sources
            .iter()
            .find(|&&(a, b, _)| a <= start && end <= b)
            .map_or("shared", |s| s.2);
        result.push(Part {
            kind,
            value,
            source,
        });
        Some(())
    };
    let mut last = 0;
    for (start, end, field) in spans {
        if start < last {
            return None;
        }
        if start > last {
            push(last, start, "literal")?;
        }
        push(
            start,
            end,
            match field {
                0 => "era",
                1 | 20 => "year",
                2 | 26 => "month",
                3 => "day",
                4 | 5 | 15 | 16 => "hour",
                6 => "minute",
                7 => "second",
                8 => "fractionalSecond",
                9 | 19 | 25 => "weekday",
                14 | 35 | 36 => "dayPeriod",
                17 | 23 | 24 | 29 | 31..=33 => "timeZoneName",
                30 => "yearName",
                34 => "relatedYear",
                _ => "unknown",
            },
        )?;
        last = end;
    }
    if last < text.len() {
        push(last, text.len(), "literal")?;
    }
    Some(result)
}
