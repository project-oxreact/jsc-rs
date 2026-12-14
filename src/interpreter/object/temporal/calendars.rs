// SPDX-License-Identifier: BSD-3-Clause
//! Read branded calendar slots and resolve already-coerced VM arguments.
use super::*;
use crate::temporal::partial_date::PartialKind;

pub(super) enum DateFieldMode {
    Complete,
    Partial,
}

impl Runtime<'_> {
    pub(super) fn calendar_slot(&self, value: &R) -> Option<CalendarId> {
        self.plain_date_slot(value)
            .map(|date| date.calendar)
            .or_else(|| self.partial_slot(value).map(|p| p.iso.calendar))
            .or_else(|| self.plain_date_time_slot(value).map(|p| p.date.calendar))
    }

    pub(super) fn calendar_identifier(
        &self,
        value: &R,
        site: Site<'_>,
    ) -> Result<CalendarId, Error> {
        if let Some(id) = self.calendar_slot(value) {
            return Ok(id);
        }
        if !value.is_string_like() {
            return Err(self.throw_type_error("calendar must be a string or Temporal object", site));
        }
        parse_calendar_identifier(&value_to_string(value)?)
            .map_err(|e| self.throw_temporal_error(e, site))
    }

    pub(super) fn date_fields(
        &self,
        args: &[R],
        partial: Option<PartialKind>,
        site: Site<'_>,
    ) -> Result<(CalendarFields, Overflow, CalendarId), Error> {
        self.resolve_date_fields(args, partial, DateFieldMode::Partial, site)
    }

    /// Require complete fields for construction. Updates can inherit missing
    /// fields from the receiver, but an era must always come with an eraYear.
    pub(super) fn resolve_date_fields(
        &self,
        args: &[R],
        partial: Option<PartialKind>,
        mode: DateFieldMode,
        site: Site<'_>,
    ) -> Result<(CalendarFields, Overflow, CalendarId), Error> {
        let [day, month, code, year, overflow, calendar, era, era_year] = args else {
            return Err(Error::Heap);
        };
        let id = validated_calendar(calendar)?;
        let mut fields = self.extract_calendar_fields(day, month, code, year, site)?;
        let overflow = self.parse_overflow_arg(overflow, site)?;
        if id.has_era() {
            let complete = matches!(mode, DateFieldMode::Complete);
            let month_day = partial == Some(PartialKind::MonthDay);
            let missing_pair = is_undefined(era) != is_undefined(era_year);
            let needs_year =
                !month_day || fields.month.is_some() || (complete && fields.month_code.is_none());
            if needs_year
                && fields.year.is_none()
                && (missing_pair || (complete && is_undefined(era)))
            {
                return Err(self.throw_type_error("year property must be present", site));
            }
            if missing_pair {
                return Err(self.throw_type_error(
                    "era and eraYear must both be present or both absent",
                    site,
                ));
            }
            if complete && partial != Some(PartialKind::YearMonth) && fields.day.is_none() {
                return Err(self.throw_type_error("day property must be present", site));
            }
            if complete && fields.month.is_none() && fields.month_code.is_none() {
                return Err(
                    self.throw_type_error("month or monthCode property must be present", site)
                );
            }
        }
        fields.year = self.calendar_year(id, fields.year, era, era_year, site)?;
        Ok((fields, overflow, id))
    }

    pub(super) fn calendar_year(
        &self,
        id: CalendarId,
        year: Option<i64>,
        era: &R,
        era_year: &R,
        site: Site<'_>,
    ) -> Result<Option<i64>, Error> {
        let era = if is_undefined(era) {
            None
        } else {
            Some(value_to_string(era)?)
        };
        let era_year = if is_undefined(era_year) {
            None
        } else {
            Some(double_to_i64_saturating(era_year.try_to_number()?))
        };
        id.resolve_iso_year(year, era.as_deref(), era_year)
            .map_err(|err| self.throw_temporal_error(err, site))
    }
}

pub(super) fn validated_calendar(value: &R) -> Result<CalendarId, Error> {
    if is_undefined(value) {
        return Ok(CalendarId::Iso8601);
    }
    CalendarId::from_builtin_str(&value_to_string(value)?).ok_or(Error::Heap)
}

pub(super) fn era_field(date: PlainDate, name: &str) -> R {
    match date.era() {
        None => Word::UNDEFINED.into(),
        Some((era, _)) if name == "era" => R::text(era),
        Some((_, year)) => Word::from_i32(year).into(),
    }
}
