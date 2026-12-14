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
