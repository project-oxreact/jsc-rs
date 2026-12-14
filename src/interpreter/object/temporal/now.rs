// SPDX-License-Identifier: BSD-3-Clause
//! Temporal.Now host functions. Read the wall clock once per call after
//! validating the supplied zone. Only the clock source depends on the host.
use super::*;
use crate::temporal::zoned_date_time::{TimeZoneId, ZonedDateTime};
use std::time::{SystemTime, UNIX_EPOCH};

fn exact_time(clock: SystemTime) -> Result<ExactTime, TemporalError> {
    let ns = match clock.duration_since(UNIX_EPOCH) {
        Ok(span) => span.as_nanos() as i128,
        Err(earlier) => -(earlier.duration().as_nanos() as i128),
    };
    ExactTime::from_epoch_nanoseconds(ns)
}

fn host_zone() -> TimeZoneId {
    use crate::intl::services::named_zone;
    #[cfg(feature = "system-icu")]
    let id = crate::date_zone::DateCache::host()
        .ok()
        .map(|c| c.time_zone_id().to_owned());
    #[cfg(not(feature = "system-icu"))]
    let id = std::env::var("TZ").ok();
    id.as_deref()
        .and_then(|s| named_zone(s.trim_start_matches(':')))
        .and_then(|z| TimeZoneId::from_named(z.primary))
        .or_else(|| TimeZoneId::from_named("UTC"))
        .unwrap_or(TimeZoneId::Offset(0))
}

impl Runtime<'_> {
    pub(super) fn temporal_now(&self, name: &str, arg: &R, site: Site<'_>) -> Result<R, Error> {
        if name == "timeZoneId" {
            return Ok(R::text(&host_zone().id_string()));
        }
        let read =
            || exact_time(SystemTime::now()).map_err(|err| self.throw_temporal_error(err, site));
        if name == "instant" {
            return self.create_instant_intrinsic(read()?);
        }
        let time_zone = if is_undefined(arg) {
            host_zone()
        } else if let Some(z) = self.zoned_date_time_slot(arg) {
            z.time_zone
        } else if !arg.is_string_like() {
            return Err(self.throw_type_error("time zone must be a string or ZonedDateTime", site));
        } else {
            self.resolve_time_zone_arg(arg, site)?
        };
        let zdt = ZonedDateTime {
            exact: read()?,
            time_zone,
            calendar: CalendarId::Iso8601,
        };
        if name == "zonedDateTimeISO" {
            return self.create_zoned_date_time_intrinsic(zdt);
        }
        let dt = zdt
            .local_date_time()
            .map_err(|err| self.throw_temporal_error(err, site))?;
        match name {
            "plainDateISO" => self.create_plain_date_intrinsic(dt.date),
            "plainDateTimeISO" => self.create_plain_date_time_intrinsic(dt),
            "plainTimeISO" => self.create_plain_time_intrinsic(dt.time),
            _ => Err(Error::Heap),
        }
    }
}
