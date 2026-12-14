// SPDX-License-Identifier: BSD-3-Clause
//! Temporal-specific restrictions on the already coerced Intl options.
//! Use the same branded input projection as DateTimeFormat. Zoned values
//! supply their own time zone and are formatted as the underlying Instant.
use super::*;
use crate::intl::services::{calendar_for_locale, calendar_id};
use crate::intl_date_time_format::temporal::TemporalInput;

impl Runtime<'_> {
    pub(super) fn temporal_format_locale(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let input = self.temporal_input(&args[0]).ok_or(Error::Heap)?;
        let options = &args[2..];
        let date_style = !is_undefined(&options[17]);
        let time_style = !is_undefined(&options[18]);
        if (date_style || time_style) && options[5..=15].iter().any(|v| !is_undefined(v)) {
            return Err(self.throw_type_error(
                "dateStyle and timeStyle may not be used with other DateTimeFormat options",
                site,
            ));
        }
        match input {
            TemporalInput::Date(_) | TemporalInput::Partial(_) if time_style => {
                return Err(self.throw_type_error(
                    "timeStyle is specified while formatting date is requested",
                    site,
                ));
            }
            TemporalInput::Time(_) if date_style => {
                return Err(self.throw_type_error(
                    "dateStyle is specified while formatting time is requested",
                    site,
                ));
            }
            TemporalInput::ZonedDateTime => {
                if !is_undefined(&options[4]) {
                    return Err(self.throw_type_error("ZonedDateTime.toLocaleString does not accept a timeZone option; the ZonedDateTime's time zone is used",site));
                }
                let z = self.zoned_date_time_slot(&args[0]).ok_or(Error::Heap)?;
                if z.calendar != CalendarId::Iso8601 {
                    let locales = args[1].object()?;
                    let mut calendar = None;
                    if !is_undefined(&options[0]) {
                        calendar = calendar_id(&value_to_string(&options[0])?)
                    }
                    for i in 0..locales.array_length()? {
                        if calendar.is_some() {
                            break;
                        }
                        calendar = calendar_for_locale(&value_to_string(&locales.array_get(i)?)?);
                    }
                    if calendar.unwrap_or("gregory") != z.calendar.as_str() {
                        return Err(self.throw_range_error(
                            "ZonedDateTime calendar does not match locale calendar",
                            site,
                        ));
                    }
                }
                let mut forwarded = args.to_vec();
                forwarded[0] = self.create_instant_intrinsic(z.exact)?;
                forwarded[6] = R::text(&z.time_zone.id_string());
                if !date_style
                    && !time_style
                    && is_undefined(&options[5])
                    && options[7..=15].iter().all(is_undefined)
                {
                    forwarded[17] = R::text("short");
                }
                return self.intl_datetime_method("partialLocale", &forwarded, site);
            }
            _ => {}
        }
        self.intl_datetime_method("partialLocale", args, site)
    }
}
