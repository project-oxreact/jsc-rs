// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
/*
 * Copyright (C) 2022 Apple Inc. All rights reserved.
 * Copyright (C) 2022 Sony Interactive Entertainment Inc.
 * Copyright (C) 2025 Igalia, S.L. All rights reserved.
 * Copyright (C) 2026 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */
//! WebKit 6468bf53 CalendarICUBridge.cpp resolves monthCode to an ordinal
//! *before* applying the ISO fallback outside the astronomical range. ICU
//! can reject an impossible walk. Keep that step separate from ISO storage.
#![allow(unsafe_code)]
use super::{CalendarId, year::epoch};
use crate::date_zone::icu::{open_library, symbol};
use crate::temporal::ParsedMonthCode;
use std::{
    ffi::{c_char, c_void},
    sync::OnceLock,
};

type Ptr = *mut c_void;
type Status = *mut i32;
struct Api {
    open: unsafe extern "C" fn(*const u16, i32, *const c_char, i32, Status) -> Ptr,
    close: unsafe extern "C" fn(Ptr),
    millis: unsafe extern "C" fn(Ptr, f64, Status),
    set: unsafe extern "C" fn(Ptr, i32, i32),
    get: unsafe extern "C" fn(*const c_void, i32, Status) -> i32,
    time: unsafe extern "C" fn(*const c_void, Status) -> f64,
}
fn load() -> Result<Api, String> {
    let (lib, v) = open_library()?;
    // Signatures from unicode/ucal.h. The process keeps ICU loaded.
    Ok(Api {
        open: symbol(lib, "ucal_open", v)?,
        close: symbol(lib, "ucal_close", v)?,
        millis: symbol(lib, "ucal_setMillis", v)?,
        set: symbol(lib, "ucal_set", v)?,
        get: symbol(lib, "ucal_get", v)?,
        time: symbol(lib, "ucal_getMillis", v)?,
    })
}
struct Cursor(&'static Api, Ptr);
impl Drop for Cursor {
    fn drop(&mut self) {
        // SAFETY: the cursor uniquely owns this non-null ucal_open result.
        unsafe { (self.0.close)(self.1) }
    }
}
const MONTH: i32 = 2;
const DAY: i32 = 5;
const LEAP: i32 = 22;
const MS: f64 = 86400000.;
impl Cursor {
    fn open(id: CalendarId) -> Option<Self> {
        static API: OnceLock<Result<Api, String>> = OnceLock::new();
        let api = API.get_or_init(load).as_ref().ok()?;
        let locale = if id == CalendarId::Chinese {
            c"und@calendar=chinese"
        } else {
            c"und@calendar=dangi"
        };
        let utc = [85u16, 84, 67];
        let mut status = 0;
        // SAFETY: three UTF-16 code units and a constant NUL-terminated
        // locale are valid for this call. ICU copies both inputs.
        let ptr = unsafe { (api.open)(utc.as_ptr(), 3, locale.as_ptr(), 0, &mut status) };
        if ptr.is_null() {
            return None;
        }
        (status <= 0).then_some(Self(api, ptr))
    }
    fn read(&mut self, t: f64) -> Option<(i32, bool, i32)> {
        let mut status = 0;
        // SAFETY: exclusive live cursor, valid UCalendarDateFields and
        // writable UErrorCode for each call. No pointer escapes.
        unsafe {
            (self.0.millis)(self.1, t, &mut status);
            let m = (self.0.get)(self.1, MONTH, &mut status);
            let leap = (self.0.get)(self.1, LEAP, &mut status);
            let day = (self.0.get)(self.1, DAY, &mut status);
            (status <= 0).then_some((m + 1, leap != 0, day))
        }
    }
    fn start(&mut self, y: i32) -> Option<f64> {
        let mut t = f64::from(epoch(y, 7, 1)) * MS;
        for _ in 0..14 {
            let (m, l, d) = self.read(t)?;
            t -= f64::from(d - 1) * MS;
            if m == 1 && !l {
                self.read(t)?;
                let mut status = 0;
                // SAFETY: reset the owned calendar to the first regular
                // month with valid fields before retrieving its UTC time.
                let start = unsafe {
                    (self.0.set)(self.1, MONTH, 0);
                    (self.0.set)(self.1, LEAP, 0);
                    (self.0.set)(self.1, DAY, 1);
                    (self.0.time)(self.1, &mut status)
                };
                return (status <= 0 && start.is_finite()).then_some(start);
            }
            t -= MS;
        }
        None
    }
}

pub(super) fn ordinal(id: CalendarId, y: i32, code: ParsedMonthCode) -> Option<u8> {
    let mut count = code.month_number;
    if count == 1 && !code.is_leap_month {
        return Some(count);
    }
    let mut cal = Cursor::open(id)?;
    let mut t = cal.start(y)?;
    let last = i32::from(count) - i32::from(!code.is_leap_month);
    for _ in 0..14 {
        let (m, l, d) = cal.read(t)?;
        if m > last {
            return Some(count);
        }
        if l {
            count += 1
        }
        // Day 29 exists for every lunar month. A broken jump requires a
        // bounded walk from the original date.
        let jump = t + f64::from((29 - d).max(0)) * MS;
        let (n, extra, _) = cal.read(jump)?;
        let limit = if (n, extra) == (m, l) {
            t = jump;
            3
        } else {
            32
        };
        let mut advanced = false;
        for _ in 0..limit {
            t += MS;
            let (n, extra, _) = cal.read(t)?;
            if (n, extra) != (m, l) {
                if (n, extra) == (1, false) {
                    return Some(count);
                }
                advanced = true;
                break;
            }
        }
        if !advanced {
            return None;
        }
    }
    None
}
