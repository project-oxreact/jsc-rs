// SPDX-License-Identifier: BSD-3-Clause
//! The local time zone of a script run. With the `system-icu` feature it is the host zone,
//! read through [`crate::date_zone`]. Without the feature there is no zone: every operation
//! that needs one returns None, which the caller reports as an unsupported call. Only
//! strings that name their own zone (or none that matters) can be parsed then.
//! A portable C evaluator may supply its own UTC date-time formatter.

use super::{Field, Format, SetField};

#[cfg(feature = "system-icu")]
mod local {
    use super::{Field, Format, SetField};
    use crate::calendar::TimeType;
    use crate::date_zone::{DateCache, LocalDate};

    /// The ICU calendar of the host zone, opened by the first local operation of a run.
    #[derive(Default)]
    pub(in crate::compiler) struct Zone {
        cache: Option<DateCache>,
        failed: bool,
    }

    impl Zone {
        fn cache(&mut self) -> Option<&mut DateCache> {
            if self.cache.is_none() && !self.failed {
                self.cache = DateCache::host().ok();
                self.failed = self.cache.is_none();
            }
            self.cache.as_mut()
        }

        pub(in crate::compiler) fn get(&mut self, field: Field, time: f64) -> Option<f64> {
            let cache = self.cache()?;
            let date = LocalDate::new(time);
            Some(match field {
                Field::FullYear => date.get_full_year(cache),
                Field::Month => date.get_month(cache),
                Field::Date => date.get_date(cache),
                Field::Day => date.get_day(cache),
                Field::Hours => date.get_hours(cache),
                Field::Minutes => date.get_minutes(cache),
                Field::Seconds => date.get_seconds(cache),
                Field::Milliseconds => date.get_milliseconds(),
                Field::TimezoneOffset => date.get_timezone_offset(cache),
                Field::Year => date.get_year(cache),
            })
        }

        /// Apply a setter. Returns the new time value, which is also stored in `time`.
        pub(in crate::compiler) fn set(
            &mut self,
            field: SetField,
            time: &mut f64,
            args: &[f64],
        ) -> Option<f64> {
            let cache = self.cache()?;
            let mut date = LocalDate::new(*time);
            let result = match field {
                SetField::Milliseconds => date.set_milliseconds(cache, args),
                SetField::Seconds => date.set_seconds(cache, args),
                SetField::Minutes => date.set_minutes(cache, args),
                SetField::Hours => date.set_hours(cache, args),
                SetField::Date => date.set_date(cache, args),
                SetField::Month => date.set_month(cache, args),
                SetField::FullYear => date.set_full_year(cache, args),
                SetField::Year => date.set_year(cache, args),
            };
            *time = date.get_time();
            Some(result)
        }

        /// `new Date(year, month, ...)` in local time, not clipped.
        pub(in crate::compiler) fn components(&mut self, args: &[f64]) -> Option<f64> {
            Some(
                self.cache()?
                    .date_from_components(args, TimeType::LocalTime),
            )
        }

        /// `DateCache::parseDate`, not clipped.
        pub(in crate::compiler) fn parse(&mut self, units: &[u16]) -> Option<f64> {
            Some(self.cache()?.parse_date(units))
        }

        pub(in crate::compiler) fn format(&mut self, format: Format, time: f64) -> Option<String> {
            let cache = self.cache()?;
            Some(match format {
                Format::DateAndTime => cache.to_date_time_string(time),
                Format::Date => cache.to_date_string(time),
                Format::Time => cache.to_time_string(time),
            })
        }
    }
}

#[cfg(not(feature = "system-icu"))]
mod local {
    use super::{Field, Format, SetField};
    use crate::calendar::LocalTimeOffset;

    /// No local time zone is available. See the module documentation.
    #[derive(Default)]
    pub(in crate::compiler) struct Zone {
        pub(in crate::compiler) formatter: Option<fn(f64) -> Option<String>>,
    }

    impl Zone {
        pub(in crate::compiler) fn get(&mut self, _: Field, time: f64) -> Option<f64> {
            (!time.is_finite()).then_some(f64::NAN)
        }

        pub(in crate::compiler) fn set(
            &mut self,
            _: SetField,
            _: &mut f64,
            _: &[f64],
        ) -> Option<f64> {
            None
        }

        pub(in crate::compiler) fn components(&mut self, _: &[f64]) -> Option<f64> {
            None
        }

        /// A string is decided without a zone if its offset lookup is never needed. A date
        /// string with no zone of its own is local time, and then there is nothing to answer.
        pub(in crate::compiler) fn parse(&mut self, units: &[u16]) -> Option<f64> {
            let mut needed = false;
            let value = crate::date_legacy::parse_date(units, |_, _| {
                needed = true;
                LocalTimeOffset::default()
            });
            (!needed).then_some(value)
        }

        pub(in crate::compiler) fn format(&mut self, format: Format, time: f64) -> Option<String> {
            if !time.is_finite() {
                return Some("Invalid Date".into());
            }
            match format {
                Format::DateAndTime => self.formatter?(time),
                _ => None,
            }
        }
    }
}

pub(in crate::compiler) use local::Zone;
