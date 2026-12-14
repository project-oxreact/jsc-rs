// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Exact nanosecond arithmetic, rounding, and formatting for `Temporal.Instant`.
//!
//! Adapted from WebKit revision `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//! * `Source/JavaScriptCore/runtime/TemporalInstant.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalInstantPrototype.cpp`
//! * `Source/JavaScriptCore/runtime/ISO8601.h` and `.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/InstantCore.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/Rounding.cpp`

use super::duration::{DifferenceSettings, round_time_duration, temporal_duration_from_internal};
use super::iso::{
    NS_PER_DAY, NS_PER_HOUR, NS_PER_MICROSECOND, NS_PER_MILLISECOND, NS_PER_MINUTE, NS_PER_SECOND,
};
use super::{Duration, InternalDuration, TemporalError};
use crate::calendar;

/// Minimum representable epoch nanoseconds (`-10^8` days = `-8.64e21` ns).
pub(crate) const MIN_EPOCH_NS: i128 = -8_640_000_000_000_i128 * NS_PER_SECOND;
/// Maximum representable epoch nanoseconds (`+10^8` days = `+8.64e21` ns).
pub(crate) const MAX_EPOCH_NS: i128 = 8_640_000_000_000_i128 * NS_PER_SECOND;

/// Validated `Temporal.Instant` epoch nanoseconds (`ISO8601::ExactTime`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ExactTime(pub(crate) i128);

impl ExactTime {
    pub(crate) const fn is_valid(self) -> bool {
        self.0 >= MIN_EPOCH_NS && self.0 <= MAX_EPOCH_NS
    }

    pub(crate) fn from_epoch_nanoseconds(ns: i128) -> Result<Self, TemporalError> {
        let exact = Self(ns);
        if !exact.is_valid() {
            return Err(TemporalError::range(format!(
                "{ns} epoch nanoseconds is outside of the supported range for Temporal.Instant"
            )));
        }
        Ok(exact)
    }

    pub(crate) fn from_epoch_milliseconds(ms: f64) -> Result<Self, TemporalError> {
        if !ms.is_finite() || ms.trunc() != ms {
            return Err(TemporalError::range(format!(
                "{ms} is not a valid integer number of epoch milliseconds"
            )));
        }
        if ms.abs() > 8.64e15 {
            return Err(TemporalError::range(
                "epoch nanoseconds is outside of supported range for Temporal.Instant",
            ));
        }
        let exact = Self(i128::from(ms as i64) * NS_PER_MILLISECOND);
        if !exact.is_valid() {
            return Err(TemporalError::range(format!(
                "{} epoch nanoseconds is outside of supported range for Temporal.Instant",
                exact.0
            )));
        }
        Ok(exact)
    }

    /// `floor(epochNanoseconds / 10^6)` (`ISO8601::ExactTime::floorEpochMilliseconds`).
    pub(crate) const fn floor_epoch_milliseconds(self) -> i64 {
        self.0.div_euclid(NS_PER_MILLISECOND) as i64
    }

    pub(crate) const fn compare(self, other: Self) -> i32 {
        if self.0 > other.0 {
            1
        } else if self.0 < other.0 {
            -1
        } else {
            0
        }
    }

    /// `AddDurationToInstant` (`TemporalInstantPrototype.cpp` + `ExactTime::add`).
    pub(crate) fn add_duration(
        self,
        duration: Duration,
        subtract: bool,
    ) -> Result<Self, TemporalError> {
        let d = if subtract {
            duration.negated()
        } else {
            duration
        };
        if d.years != 0 {
            return Err(TemporalError::range(
                "Adding years not supported by Temporal.Instant. Try Temporal.ZonedDateTime instead",
            ));
        }
        if d.months != 0 {
            return Err(TemporalError::range(
                "Adding months not supported by Temporal.Instant. Try Temporal.ZonedDateTime instead",
            ));
        }
        if d.weeks != 0 {
            return Err(TemporalError::range(
                "Adding weeks not supported by Temporal.Instant. Try Temporal.ZonedDateTime instead",
            ));
        }
        if d.days != 0 {
            return Err(TemporalError::range(
                "Adding days not supported by Temporal.Instant. Try Temporal.ZonedDateTime instead",
            ));
        }

        let range_err = || {
            TemporalError::range(if subtract {
                "Subtraction is outside of supported range for Temporal.Instant"
            } else {
                "Addition is outside of supported range for Temporal.Instant"
            })
        };

        let mut ns = self.0;
        ns = ns
            .checked_add(
                i128::from(d.hours)
                    .checked_mul(NS_PER_HOUR)
                    .ok_or_else(range_err)?,
            )
            .ok_or_else(range_err)?;
        ns = ns
            .checked_add(
                i128::from(d.minutes)
                    .checked_mul(NS_PER_MINUTE)
                    .ok_or_else(range_err)?,
            )
            .ok_or_else(range_err)?;
        ns = ns
            .checked_add(
                i128::from(d.seconds)
                    .checked_mul(NS_PER_SECOND)
                    .ok_or_else(range_err)?,
            )
            .ok_or_else(range_err)?;
        ns = ns
            .checked_add(
                i128::from(d.milliseconds)
                    .checked_mul(NS_PER_MILLISECOND)
                    .ok_or_else(range_err)?,
            )
            .ok_or_else(range_err)?;
        ns = ns
            .checked_add(
                d.microseconds
                    .checked_mul(NS_PER_MICROSECOND)
                    .ok_or_else(range_err)?,
            )
            .ok_or_else(range_err)?;
        ns = ns.checked_add(d.nanoseconds).ok_or_else(range_err)?;

        let result = Self(ns);
        if !result.is_valid() {
            return Err(range_err());
        }
        Ok(result)
    }

    /// `RoundTemporalInstant` (`ISO8601::ExactTime::round`).
    pub(crate) fn round(
        self,
        increment: u64,
        unit: TimeUnit,
        mode: RoundingMode,
    ) -> Result<Self, TemporalError> {
        validate_instant_rounding_increment(increment, unit)?;
        let increment_ns = i128::from(increment) * unit.length_in_nanoseconds();
        let rounded = round_number_to_increment_as_if_positive(self.0, increment_ns, mode);
        let result = Self(rounded);
        if !result.is_valid() {
            return Err(TemporalError::range(
                "Rounded instant is outside of supported range for Temporal.Instant",
            ));
        }
        Ok(result)
    }

    /// `DifferenceTemporalInstant` (`TemporalInstantPrototype.cpp:188-216`).
    pub(crate) fn difference(
        self,
        other: Self,
        settings: DifferenceSettings,
        since: bool,
    ) -> Result<Duration, TemporalError> {
        let diff_ns = other.0 - self.0;
        let rounded = round_time_duration(
            diff_ns,
            settings.rounding_increment,
            settings.smallest_unit,
            settings.rounding_mode,
        )?;
        let mut dur = temporal_duration_from_internal(
            InternalDuration::from_time(rounded),
            settings.largest_unit,
        )?;
        if since {
            dur = dur.negated();
        }
        Ok(dur)
    }
}

/// Time units accepted by `Temporal.Instant.prototype.round` and `toString`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimeUnit {
    Hour,
    Minute,
    Second,
    Millisecond,
    Microsecond,
    Nanosecond,
}

impl TimeUnit {
    /// Parses a Temporal unit string (singular or plural), rejecting date units and `"auto"`.
    pub(crate) fn parse_time_unit(s: &str) -> Result<Self, TemporalError> {
        let singular = s.strip_suffix('s').unwrap_or(s);
        match singular {
            "hour" => Ok(Self::Hour),
            "minute" => Ok(Self::Minute),
            "second" => Ok(Self::Second),
            "millisecond" => Ok(Self::Millisecond),
            "microsecond" => Ok(Self::Microsecond),
            "nanosecond" => Ok(Self::Nanosecond),
            "year" | "month" | "week" | "day" => {
                Err(TemporalError::range("smallestUnit is a disallowed unit"))
            }
            _ if s == "auto" => Err(TemporalError::range("smallestUnit cannot be \"auto\"")),
            _ => Err(TemporalError::range("invalid Temporal unit")),
        }
    }

    pub(crate) const fn length_in_nanoseconds(self) -> i128 {
        match self {
            Self::Hour => NS_PER_HOUR,
            Self::Minute => NS_PER_MINUTE,
            Self::Second => NS_PER_SECOND,
            Self::Millisecond => NS_PER_MILLISECOND,
            Self::Microsecond => NS_PER_MICROSECOND,
            Self::Nanosecond => 1,
        }
    }

    /// Maximum rounding increment for `Temporal.Instant.prototype.round` (inclusive, divides 24h).
    pub(crate) const fn maximum_instant_increment(self) -> u64 {
        match self {
            Self::Hour => 24,
            Self::Minute => 1_440,
            Self::Second => 86_400,
            Self::Millisecond => 86_400_000,
            Self::Microsecond => 86_400_000_000,
            Self::Nanosecond => 86_400_000_000_000,
        }
    }
}

/// The nine ECMAScript Temporal rounding modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RoundingMode {
    Ceil,
    Floor,
    Expand,
    Trunc,
    HalfCeil,
    HalfFloor,
    HalfExpand,
    HalfTrunc,
    HalfEven,
}

impl RoundingMode {
    pub(crate) fn parse(s: &str) -> Result<Self, TemporalError> {
        match s {
            "ceil" => Ok(Self::Ceil),
            "floor" => Ok(Self::Floor),
            "expand" => Ok(Self::Expand),
            "trunc" => Ok(Self::Trunc),
            "halfCeil" => Ok(Self::HalfCeil),
            "halfFloor" => Ok(Self::HalfFloor),
            "halfExpand" => Ok(Self::HalfExpand),
            "halfTrunc" => Ok(Self::HalfTrunc),
            "halfEven" => Ok(Self::HalfEven),
            _ => Err(TemporalError::range(
                "roundingMode must be \"ceil\", \"floor\", \"expand\", \"trunc\", \"halfCeil\", \"halfFloor\", \"halfExpand\", \"halfTrunc\", or \"halfEven\"",
            )),
        }
    }

    pub(crate) const fn negate(self) -> Self {
        match self {
            Self::Ceil => Self::Floor,
            Self::Floor => Self::Ceil,
            Self::HalfCeil => Self::HalfFloor,
            Self::HalfFloor => Self::HalfCeil,
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnsignedRoundingMode {
    Zero,
    Infinity,
    HalfZero,
    HalfInfinity,
    HalfEven,
}

pub(crate) const fn get_unsigned_rounding_mode(
    mode: RoundingMode,
    is_negative: bool,
) -> UnsignedRoundingMode {
    if is_negative {
        match mode {
            RoundingMode::Ceil | RoundingMode::Trunc => UnsignedRoundingMode::Zero,
            RoundingMode::Floor | RoundingMode::Expand => UnsignedRoundingMode::Infinity,
            RoundingMode::HalfCeil | RoundingMode::HalfTrunc => UnsignedRoundingMode::HalfZero,
            RoundingMode::HalfFloor | RoundingMode::HalfExpand => {
                UnsignedRoundingMode::HalfInfinity
            }
            RoundingMode::HalfEven => UnsignedRoundingMode::HalfEven,
        }
    } else {
        match mode {
            RoundingMode::Ceil | RoundingMode::Expand => UnsignedRoundingMode::Infinity,
            RoundingMode::Floor | RoundingMode::Trunc => UnsignedRoundingMode::Zero,
            RoundingMode::HalfCeil | RoundingMode::HalfExpand => UnsignedRoundingMode::HalfInfinity,
            RoundingMode::HalfFloor | RoundingMode::HalfTrunc => UnsignedRoundingMode::HalfZero,
            RoundingMode::HalfEven => UnsignedRoundingMode::HalfEven,
        }
    }
}

/// `ApplyUnsignedRoundingMode` (`Rounding.cpp:54-87`).
pub(crate) fn apply_unsigned_rounding_mode(
    x_num: i128,
    x_den: i128,
    r1: i128,
    r2: i128,
    mode: UnsignedRoundingMode,
) -> i128 {
    if x_num == r1 * x_den {
        return r1;
    }
    match mode {
        UnsignedRoundingMode::Zero => r1,
        UnsignedRoundingMode::Infinity => r2,
        UnsignedRoundingMode::HalfZero
        | UnsignedRoundingMode::HalfInfinity
        | UnsignedRoundingMode::HalfEven => {
            let doubled_x = x_num * 2;
            let sum_of_bounds = (r1 + r2) * x_den;
            if doubled_x < sum_of_bounds {
                return r1;
            }
            if doubled_x > sum_of_bounds {
                return r2;
            }
            match mode {
                UnsignedRoundingMode::HalfZero => r1,
                UnsignedRoundingMode::HalfInfinity => r2,
                UnsignedRoundingMode::HalfEven => {
                    if (r1 / (r2 - r1)) % 2 == 0 {
                        r1
                    } else {
                        r2
                    }
                }
                UnsignedRoundingMode::Zero | UnsignedRoundingMode::Infinity => unreachable!(),
            }
        }
    }
}

/// `RoundNumberToIncrementAsIfPositive` (`Rounding.cpp:150-172`).
pub(crate) fn round_number_to_increment_as_if_positive(
    x: i128,
    increment: i128,
    mode: RoundingMode,
) -> i128 {
    let quotient = x / increment;
    let remainder = x % increment;
    if remainder == 0 {
        return x;
    }
    let unsigned_mode = get_unsigned_rounding_mode(mode, false);
    let (r1, r2) = if x < 0 {
        (quotient - 1, quotient)
    } else {
        (quotient, quotient + 1)
    };
    apply_unsigned_rounding_mode(x, increment, r1, r2, unsigned_mode) * increment
}

/// `RoundNumberToIncrement` (`Rounding.cpp:176-198`).
pub(crate) fn round_number_to_increment_i128(x: i128, increment: i128, mode: RoundingMode) -> i128 {
    let quotient = x / increment;
    let remainder = x % increment;
    if remainder == 0 {
        return x;
    }
    let is_negative = x < 0;
    let unsigned_mode = get_unsigned_rounding_mode(mode, is_negative);
    let r1 = quotient.abs();
    let r2 = r1 + 1;
    let rounded = apply_unsigned_rounding_mode(x.abs(), increment, r1, r2, unsigned_mode);
    let signed = if is_negative { -rounded } else { rounded };
    signed * increment
}

/// `ValidateTemporalRoundingIncrement(increment, dividend, inclusive)` (`Rounding.cpp:204-227`).
pub(crate) fn validate_rounding_increment(
    increment: u64,
    dividend: Option<u64>,
    inclusive: bool,
) -> Result<(), TemporalError> {
    let max = match dividend {
        None => 1_000_000_000_u64,
        Some(d) if inclusive => d,
        Some(d) if d > 1 => d - 1,
        Some(_) => 1,
    };
    if increment < 1 || increment > max {
        return Err(TemporalError::range("rounding increment is out of range"));
    }
    if let Some(d) = dividend
        && !d.is_multiple_of(increment)
    {
        return Err(TemporalError::range(
            "roundingIncrement does not divide evenly",
        ));
    }
    Ok(())
}

/// Validates `roundingIncrement` option value (1..=10^9) before unit division checks.
pub(crate) fn parse_rounding_increment(value: f64) -> Result<u64, TemporalError> {
    if value.is_nan() {
        return Err(TemporalError::range("roundingIncrement is NaN"));
    }
    if !value.is_finite() {
        return Err(TemporalError::range(
            "roundingIncrement must be a finite integer",
        ));
    }
    let truncated = value.trunc();
    if !(1.0..=1e9).contains(&truncated) {
        return Err(TemporalError::range(
            "roundingIncrement must be in the range 1 to 10^9 inclusive",
        ));
    }
    Ok(truncated as u64)
}

/// `ValidateTemporalRoundingIncrement(increment, maximum, true)`.
pub(crate) fn validate_instant_rounding_increment(
    increment: u64,
    unit: TimeUnit,
) -> Result<(), TemporalError> {
    let max = unit.maximum_instant_increment();
    if increment < 1 || increment > max {
        return Err(TemporalError::range("rounding increment is out of range"));
    }
    if !max.is_multiple_of(increment) {
        return Err(TemporalError::range(
            "roundingIncrement does not divide evenly",
        ));
    }
    Ok(())
}

/// Seconds string precision for `Temporal.Instant.prototype.toString`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Precision {
    Auto,
    Minute,
    Fixed(u8),
}

/// `PrecisionData` from `ToSecondsStringPrecisionRecord`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PrecisionData {
    pub(crate) precision: Precision,
    pub(crate) unit: TimeUnit,
    pub(crate) increment: u64,
}

/// `ToSecondsStringPrecisionRecord(smallestUnit, fractionalDigitCount)`.
pub(crate) fn to_seconds_string_precision(
    smallest_unit: Option<TimeUnit>,
    fractional_digits: Option<u8>,
) -> PrecisionData {
    match smallest_unit {
        Some(TimeUnit::Minute) => PrecisionData {
            precision: Precision::Minute,
            unit: TimeUnit::Minute,
            increment: 1,
        },
        Some(TimeUnit::Second) => PrecisionData {
            precision: Precision::Fixed(0),
            unit: TimeUnit::Second,
            increment: 1,
        },
        Some(TimeUnit::Millisecond) => PrecisionData {
            precision: Precision::Fixed(3),
            unit: TimeUnit::Millisecond,
            increment: 1,
        },
        Some(TimeUnit::Microsecond) => PrecisionData {
            precision: Precision::Fixed(6),
            unit: TimeUnit::Microsecond,
            increment: 1,
        },
        Some(TimeUnit::Nanosecond) => PrecisionData {
            precision: Precision::Fixed(9),
            unit: TimeUnit::Nanosecond,
            increment: 1,
        },
        Some(TimeUnit::Hour) | None => match fractional_digits {
            None => PrecisionData {
                precision: Precision::Auto,
                unit: TimeUnit::Nanosecond,
                increment: 1,
            },
            Some(0) => PrecisionData {
                precision: Precision::Fixed(0),
                unit: TimeUnit::Second,
                increment: 1,
            },
            Some(d) if d <= 3 => PrecisionData {
                precision: Precision::Fixed(d),
                unit: TimeUnit::Millisecond,
                increment: 10_u64.pow(u32::from(3 - d)),
            },
            Some(d) if d <= 6 => PrecisionData {
                precision: Precision::Fixed(d),
                unit: TimeUnit::Microsecond,
                increment: 10_u64.pow(u32::from(6 - d)),
            },
            Some(d) => PrecisionData {
                precision: Precision::Fixed(d),
                unit: TimeUnit::Nanosecond,
                increment: 10_u64.pow(u32::from(9 - d)),
            },
        },
    }
}

/// Formats `±HH:MM` from an offset in nanoseconds (rounded to nearest minute per spec).
fn format_offset_rounded(offset_ns: i64) -> String {
    let ns_per_min = NS_PER_MINUTE as i64;
    let sign = if offset_ns < 0 { '-' } else { '+' };
    let abs_ns = offset_ns.unsigned_abs();
    let total_minutes = (abs_ns + (ns_per_min as u64) / 2) / (ns_per_min as u64);
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    format!("{sign}{hours:02}:{minutes:02}")
}

/// `TemporalInstantToString` (`InstantCore.cpp:39-97`).
pub(crate) fn format_instant(
    exact_time: ExactTime,
    offset_ns: Option<i64>,
    precision: Precision,
) -> String {
    let adjusted_ns = exact_time.0 + i128::from(offset_ns.unwrap_or(0));
    let epoch_days = adjusted_ns.div_euclid(NS_PER_DAY) as i32;
    let ns_in_day = adjusted_ns.rem_euclid(NS_PER_DAY);

    let (year, month0, day) = calendar::year_month_day_from_days(epoch_days);
    let month = month0 + 1;

    let hour = (ns_in_day / NS_PER_HOUR) as u32;
    let rem = ns_in_day % NS_PER_HOUR;
    let minute = (rem / NS_PER_MINUTE) as u32;
    let rem = rem % NS_PER_MINUTE;
    let second = (rem / NS_PER_SECOND) as u32;
    let fraction = (rem % NS_PER_SECOND) as u32;

    let mut out = if year < 0 {
        format!(
            "-{:06}-{month:02}-{day:02}T{hour:02}:{minute:02}",
            year.unsigned_abs()
        )
    } else if year > 9999 {
        format!("+{year:06}-{month:02}-{day:02}T{hour:02}:{minute:02}")
    } else {
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}")
    };

    match precision {
        Precision::Minute => {}
        Precision::Auto => {
            out.push_str(&format!(":{second:02}"));
            if fraction != 0 {
                let padded = format!("{fraction:09}");
                let trimmed = padded.trim_end_matches('0');
                out.push('.');
                out.push_str(trimmed);
            }
        }
        Precision::Fixed(digits) => {
            out.push_str(&format!(":{second:02}"));
            if digits > 0 {
                let padded = format!("{fraction:09}");
                out.push('.');
                out.push_str(&padded[..usize::from(digits)]);
            }
        }
    }

    match offset_ns {
        Some(off) => out.push_str(&format_offset_rounded(off)),
        None => out.push('Z'),
    }
    out
}
