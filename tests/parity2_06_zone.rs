// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::intl::services::{calendar_id, named_zone, supported_values};

#[test]
fn links_are_not_primary_names() {
    let link = named_zone("uS/eAsTeRn").unwrap();
    assert_eq!(
        (link.identifier, link.primary),
        ("US/Eastern", "America/New_York")
    );
    assert_eq!(named_zone("Asia/Calcutta").unwrap().primary, "Asia/Kolkata");
    assert_eq!(named_zone("Etc/GMT").unwrap().primary, "UTC");
    for bad in ["PST", "Etc/Unknown", "GMT+2", "UTC\0"] {
        assert!(named_zone(bad).is_none());
    }
    let primary = supported_values("timeZone").unwrap();
    assert_eq!(primary.len(), 445);
    assert!(primary.is_sorted());
    assert!(!primary.contains(&link.identifier));
    assert_eq!(calendar_id("ISLAMICC"), Some("islamic-civil"));
    assert_eq!(calendar_id("fake"), None);
}

#[cfg(feature = "system-icu")]
#[test]
fn transitions_and_inverse_offsets() {
    use jsc_rs::date_zone::DateCache;
    let mut ny = DateCache::new("America/New_York").unwrap();
    let spring = 1615705200000;
    let fall = 1636264800000;
    assert_eq!(ny.transition(spring, true).unwrap(), Some(fall));
    assert_eq!(ny.transition(fall, false).unwrap(), Some(spring));
    assert_eq!(ny.offset_at(spring - 1), Some(-18000000));
    assert_eq!(ny.offset_at(spring), Some(-14400000));
    assert!(ny.possible_instants(1615689000000).unwrap().is_empty());
    assert_eq!(
        ny.possible_instants(1636248600000).unwrap(),
        [1636263000000, 1636266600000]
    );
    let mut apia = DateCache::new("Pacific/Apia").unwrap();
    assert!(apia.possible_instants(1325246400000).unwrap().is_empty());
    assert_eq!(
        DateCache::new("UTC").unwrap().transition(0, true).unwrap(),
        None
    );
}

#[test]
fn calendar_lookup_respects_aliases_extensions_and_unsupported_types() {
    use jsc_rs::intl::services::calendar_for_locale;
    let ids = supported_values("calendar").unwrap();
    assert_eq!(ids.len(), 16);
    for id in ids {
        assert_eq!(calendar_id(&id.to_ascii_uppercase()), Some(id));
        assert_eq!(calendar_for_locale(&format!("fr-FR-u-ca-{id}")), Some(id));
    }
    for (request, expected) in [
        ("de-DE", "gregory"),
        ("th-TH", "buddhist"),
        ("fa-IR-u-nu-latn", "persian"),
        ("fa-IR-u-ca-foobar", "persian"),
        ("ja-JP-u-ca-japanese", "japanese"),
        ("ar-EG-u-ca-islamic", "islamic-tbla"),
        ("en-u-ca-islamicc", "islamic-civil"),
        ("fr-u-ca-ethiopic-amete-alem", "ethioaa"),
        ("de-XX-u-ca-iso8601", "iso8601"),
    ] {
        assert_eq!(calendar_for_locale(request), Some(expected), "{request}");
    }
    assert_eq!(calendar_for_locale("zz-ZZ-u-ca-iso8601"), None);
    assert_eq!(calendar_for_locale("bad_locale"), None);
    assert_eq!(calendar_id("islamic-rgsa"), None);
}

#[test]
fn pinned_rules_cover_all_links_and_primary_names() {
    let mut links = 0;
    for row in include_str!("../src/intl/services/zones.tsv").lines() {
        let (id, primary) = row.split_once('\t').unwrap();
        let zone = named_zone(&id.to_ascii_lowercase()).unwrap();
        assert_eq!(zone.identifier, id);
        assert_eq!(zone.primary, primary);
        let root = named_zone(primary).unwrap();
        assert_eq!(root.identifier, root.primary);
        let rules = zone.rules().unwrap();
        assert_eq!(rules.offset_at(0), root.rules().unwrap().offset_at(0));
        links += usize::from(id != primary);
    }
    assert_eq!(links, 154);
}

#[test]
fn transition_search_skips_rule_only_changes_and_respects_time_limits() {
    use jsc_rs::calendar::Int64Milliseconds as Time;
    for (zone, ms, previous, next) in [
        (
            "Europe/London",
            0,
            Some(-59_004_000_000),
            Some(57_722_400_000),
        ),
        (
            "Africa/Tripoli",
            1_609_459_200_000,
            Some(1_364_515_200_000),
            None,
        ),
        ("UTC", 0, None, None),
    ] {
        let rules = named_zone(zone).unwrap().rules().unwrap();
        #[cfg(feature = "system-icu")]
        let mut live = jsc_rs::date_zone::DateCache::new(zone).unwrap();
        for (forward, expected) in [(false, previous), (true, next)] {
            assert_eq!(rules.transition(ms, forward), expected, "{zone}");
            #[cfg(feature = "system-icu")]
            assert_eq!(live.transition(ms, forward).unwrap(), expected, "{zone}");
        }
    }
    let zone = "America/New_York";
    let rules = named_zone(zone).unwrap().rules().unwrap();
    for (ms, forward) in [
        (Time::MAX_ECMASCRIPT_TIME, true),
        (Time::MIN_ECMASCRIPT_TIME, false),
    ] {
        assert_eq!(rules.transition(ms, forward), None);
        #[cfg(feature = "system-icu")]
        assert_eq!(
            jsc_rs::date_zone::DateCache::new(zone)
                .unwrap()
                .transition(ms, forward)
                .unwrap(),
            None
        );
    }
}

#[test]
fn portable_offsets_gaps_folds_and_cycle_edges() {
    let ny = named_zone("US/Eastern").unwrap().rules().unwrap();
    let spring = 1_615_705_200_000;
    let fall = 1_636_264_800_000;
    assert_eq!(ny.transition(spring - 1, true), Some(spring));
    assert_eq!(ny.transition(spring, true), Some(fall));
    assert_eq!(ny.transition(fall, false), Some(spring));
    assert_eq!(ny.transition(fall + 1, false), Some(fall));
    assert_eq!(ny.offset_at(spring - 1), -18_000_000);
    assert_eq!(ny.offset_at(spring), -14_400_000);
    assert!(ny.possible_instants(1_615_689_000_000).unwrap().is_empty());
    assert_eq!(
        ny.possible_instants(1_636_248_600_000).unwrap(),
        [1_636_263_000_000, 1_636_266_600_000]
    );
    let lord_howe = named_zone("Australia/Lord_Howe").unwrap().rules().unwrap();
    let fold = lord_howe.possible_instants(1_617_500_700_000).unwrap();
    assert_eq!(fold.len(), 2);
    assert_eq!(fold[1] - fold[0], 1_800_000);
    assert!(
        lord_howe
            .possible_instants(1_601_777_700_000)
            .unwrap()
            .is_empty()
    );
    let apia = named_zone("Pacific/Apia").unwrap().rules().unwrap();
    assert!(
        apia.possible_instants(1_325_246_400_000)
            .unwrap()
            .is_empty()
    );
    let utc = named_zone("Etc/GMT").unwrap().rules().unwrap();
    assert_eq!(utc.offset_at(-8_640_000_000_000_000), 0);
    assert_eq!(utc.transition(0, true), None);
    assert_eq!(utc.transition(0, false), None);
    let cycle = 146_097 * 86_400_000_i64;
    let edge = 4_102_444_800_000;
    for forward in [false, true] {
        let transition = ny.transition(edge, forward).unwrap();
        assert_eq!(
            ny.transition(edge + cycle, forward),
            Some(transition + cycle)
        );
    }
}

#[cfg(feature = "system-icu")]
#[test]
fn every_historical_and_first_cycle_change_matches_live_icu() {
    use jsc_rs::{calendar::Int64Milliseconds as Time, date_zone::DateCache};
    const END: i64 = 16_725_225_600_000; // 2500-01-01T00:00Z
    for primary in supported_values("timeZone").unwrap() {
        let rules = named_zone(primary).unwrap().rules().unwrap();
        let mut live = DateCache::new(primary).unwrap();
        let mut cursor = Time::MIN_ECMASCRIPT_TIME;
        loop {
            let next = rules.transition(cursor, true);
            assert_eq!(
                next,
                live.transition(cursor, true).unwrap(),
                "{primary} {cursor}"
            );
            let Some(t) = next.filter(|&t| t < END) else {
                break;
            };
            assert!(t > cursor);
            assert_eq!(rules.transition(t + 1, false), Some(t));
            assert_ne!(rules.offset_at(t - 1), rules.offset_at(t));
            for ms in [t - 1, t] {
                assert_eq!(
                    Some(rules.offset_at(ms)),
                    live.offset_at(ms),
                    "{primary} {ms}"
                );
            }
            cursor = t;
        }
    }
}

#[cfg(feature = "system-icu")]
#[test]
fn all_primary_zones_agree_with_the_pinned_live_provider() {
    use jsc_rs::date_zone::DateCache;
    for primary in supported_values("timeZone").unwrap() {
        let rules = named_zone(primary).unwrap().rules().unwrap();
        let mut live = DateCache::new(primary).unwrap();
        for ms in [
            -2_208_988_800_000,
            0,
            1_609_459_200_000,
            1_625_097_600_000,
            4_102_444_800_000,
            16_725_225_600_000,
        ] {
            assert_eq!(
                live.offset_at(ms),
                Some(rules.offset_at(ms)),
                "{primary} {ms}"
            );
            for next in [false, true] {
                assert_eq!(
                    live.transition(ms, next).unwrap(),
                    rules.transition(ms, next),
                    "{primary} {ms} {next}"
                );
            }
        }
    }
}
