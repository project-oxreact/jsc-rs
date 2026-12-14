// SPDX-License-Identifier: BSD-3-Clause
//! Immutable UTC offsets and exclusive transitions from the pinned ICU.
//! Each primary zone has its own history. Final Gregorian rules repeat
//! every 400 years and share one verified cycle across equivalent zones.

use super::NamedZone;
use std::sync::OnceLock;

const START: i64 = 4_102_444_800_000; // 2100-01-01T00:00Z
const PERIOD: i64 = 146_097 * 86_400_000;

#[derive(Debug)]
struct Change {
    time: i64,
    offset: i32,
}

fn changes(row: &str) -> Option<Vec<Change>> {
    if row == "-" {
        return Some(Vec::new());
    }
    row.split(',')
        .map(|value| {
            let (time, offset) = value.split_once(':')?;
            Some(Change {
                time: time.parse::<i64>().ok()?.checked_mul(1000)?,
                offset: offset.parse::<i32>().ok()?.checked_mul(1000)?,
            })
        })
        .collect()
}

#[derive(Debug)]
struct Timeline {
    initial: i32,
    history: Vec<Change>,
    cycle: &'static [Change],
}

struct Row {
    name: &'static str,
    fields: &'static str,
    timeline: OnceLock<Option<Timeline>>,
}

impl Row {
    fn load(&self) -> Option<Timeline> {
        static CYCLES: OnceLock<Option<Vec<Vec<Change>>>> = OnceLock::new();
        let cycles = CYCLES
            .get_or_init(|| include_str!("cycles.tsv").lines().map(changes).collect())
            .as_ref()?;
        let mut fields = self.fields.split('\t');
        let initial = fields.next()?.parse::<i32>().ok()?.checked_mul(1000)?;
        let index = fields.next()?.parse::<usize>().ok()?;
        Some(Timeline {
            initial,
            history: changes(fields.next()?)?,
            cycle: cycles.get(index)?,
        })
    }
}

/// Pinned zone rules shared by all links to one primary IANA identifier.
/// All instants and offsets use milliseconds, including pre-epoch values.
#[derive(Clone, Copy, Debug)]
pub struct ZoneRules(&'static Timeline);

impl NamedZone {
    /// Resolve aliases through the primary identifier, retaining the original
    /// spelling on the NamedZone for DateTimeFormat.resolvedOptions.
    pub fn rules(self) -> Option<ZoneRules> {
        static ROWS: OnceLock<Vec<Row>> = OnceLock::new();
        let rows = ROWS.get_or_init(|| {
            include_str!("transitions.tsv")
                .lines()
                .filter_map(|line| {
                    let (name, fields) = line.split_once('\t')?;
                    Some(Row {
                        name,
                        fields,
                        timeline: OnceLock::new(),
                    })
                })
                .collect()
        });
        let index = rows.binary_search_by_key(&self.primary, |r| r.name).ok()?;
        let row = rows.get(index)?;
        row.timeline
            .get_or_init(|| row.load())
            .as_ref()
            .map(ZoneRules)
    }
}

impl ZoneRules {
    /// Actual UTC offset including historical base offsets and daylight time.
    pub fn offset_at(self, ms: i64) -> i32 {
        let t = self.0;
        if ms >= START && !t.cycle.is_empty() {
            let within = (ms - START) % PERIOD;
            let i = t.cycle.partition_point(|e| e.time <= within);
            if i > 0 {
                return t.cycle[i - 1].offset;
            }
        }
        let i = t.history.partition_point(|e| e.time <= ms);
        if i == 0 {
            t.initial
        } else {
            t.history[i - 1].offset
        }
    }

    /// First change strictly after the instant, or strictly before it when
    /// next is false. The first cycle's predecessor belongs to the history.
    pub fn transition(self, ms: i64, next: bool) -> Option<i64> {
        use crate::calendar::Int64Milliseconds as Time;
        self.find_change(ms, next)
            .filter(|t| (Time::MIN_ECMASCRIPT_TIME..=Time::MAX_ECMASCRIPT_TIME).contains(t))
    }

    fn find_change(self, ms: i64, next: bool) -> Option<i64> {
        let t = self.0;
        if ms < START || t.cycle.is_empty() {
            if !next {
                let i = t.history.partition_point(|e| e.time < ms);
                return Some(t.history.get(i.checked_sub(1)?)?.time);
            }
            let i = t.history.partition_point(|e| e.time <= ms);
            return match t.history.get(i) {
                Some(change) => Some(change.time),
                None => START.checked_add(t.cycle.first()?.time),
            };
        }
        let within = (ms - START) % PERIOD;
        let start = ms - within;
        if next {
            let i = t.cycle.partition_point(|e| e.time <= within);
            match t.cycle.get(i) {
                Some(change) => start.checked_add(change.time),
                None => start
                    .checked_add(PERIOD)?
                    .checked_add(t.cycle.first()?.time),
            }
        } else {
            let i = t.cycle.partition_point(|e| e.time < within);
            if i > 0 {
                start.checked_add(t.cycle[i - 1].time)
            } else if start == START {
                Some(t.history.last()?.time)
            } else {
                Some(start - PERIOD + t.cycle.last()?.time)
            }
        }
    }

    /// Return candidates in chronological order. A local gap has no
    /// candidates and a fold has two. Validate each proposed UTC instant
    /// with the real offset, including half-hour and date-line changes.
    pub fn possible_instants(self, wall_ms: i64) -> Option<Vec<i64>> {
        let mut result = Vec::with_capacity(2);
        for delta in [-86_400_000, 86_400_000] {
            let offset = self.offset_at(wall_ms.checked_add(delta)?);
            let utc = wall_ms.checked_sub(i64::from(offset))?;
            if self.offset_at(utc) == offset && !result.contains(&utc) {
                result.push(utc);
            }
        }
        result.sort_unstable();
        Some(result)
    }
}
