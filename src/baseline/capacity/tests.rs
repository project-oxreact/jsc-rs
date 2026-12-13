// SPDX-License-Identifier: BSD-3-Clause
use super::*;

const ONE: Limits = Limits {
    entries: 1,
    executable_bytes: 4096,
    metadata_bytes: 128,
};
const COST: Charge = Charge {
    executable_bytes: 4096,
    metadata_bytes: 128,
};

#[test]
fn reentrant_revocation_keeps_borrowed_code_and_charges_until_last_return() {
    let mut pool = Pool::new(ONE);
    let owner = pool.publish(String::from("compiled"), COST).unwrap();
    let running = owner.pin().unwrap();
    let suspended = owner.pin().unwrap();
    let signal = running.watchpoint();
    let code = running.enter().unwrap();
    assert!(signal.invalidate());
    assert!(!signal.invalidate());
    assert!(suspended.enter().is_none());
    assert!(owner.pin().is_none());
    drop(owner);
    assert_eq!(code, "compiled");
    drop(running);
    assert_eq!(pool.stats().resident.pins, 1);
    assert_eq!(pool.stats().resident.executable_bytes, 4096);
    assert!(pool.publish((), COST).is_err());
    drop(suspended);
    assert_eq!(pool.stats().resident, Usage::default());
    let next = pool.publish((), COST).unwrap();
    assert_eq!(next.pin().unwrap().version(), 2);
    assert!(!signal.invalidate());
    assert_eq!(pool.stats().peak.pins, 2);
}

#[test]
fn no_wrap_no_cross_pool_alias_and_no_partial_charge() {
    let mut a = Pool::new(ONE);
    let mut b = Pool::new(ONE);
    for bad in [
        Charge {
            metadata_bytes: usize::MAX,
            ..COST
        },
        Charge {
            executable_bytes: usize::MAX,
            ..COST
        },
    ] {
        assert!(a.publish((), bad).is_err());
    }
    assert_eq!(a.stats().resident, Usage::default());
    let old = a.publish((), COST).unwrap();
    let new = b.publish((), COST).unwrap();
    let lease = old.pin().unwrap();
    assert!(!new.owns(&lease));
    drop(old);
    assert!(lease.enter().is_none());
    drop(lease);
    a.next = u64::MAX;
    drop(a.publish((), COST).unwrap());
    assert!(a.publish((), COST).is_err());
}

#[test]
fn canceled_frame_drops_mapping_while_its_charge_is_still_visible() {
    struct Probe(Rc<Ledger>);
    impl Drop for Probe {
        fn drop(&mut self) {
            assert_eq!(self.0.0.get().resident.entries, 1);
        }
    }
    let mut pool = Pool::new(ONE);
    let owner = pool.publish(Probe(pool.ledger.clone()), COST).ok().unwrap();
    let pin = owner.pin().unwrap();
    drop(owner);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _pending = pin;
        panic!("host canceled");
    }));
    assert!(result.is_err());
    assert_eq!(pool.stats().resident, Usage::default());
}

#[test]
fn pressure_skips_callers_and_admission_is_transactional() {
    let mut cache = Cache::new(Limits {
        entries: 3,
        executable_bytes: 3 * 4096,
        metadata_bytes: 384,
    });
    for k in 0..3 {
        cache.admit(k, k, COST).unwrap();
    }
    let caller = cache.pin(&0).unwrap();
    drop(cache.pin(&1));
    drop(cache.pin(&2));
    let too_big = Charge {
        metadata_bytes: 257,
        ..COST
    };
    assert!(cache.admit(3, 3, too_big).is_err());
    assert_eq!(cache.stats().evictions, 0);
    assert_eq!(cache.get(&1), Some(&1));
    let big = Charge {
        metadata_bytes: 256,
        ..COST
    };
    assert_eq!(cache.admit(3, 3, big).unwrap(), [1, 2]);
    assert!(cache.accepts(&0, &caller));
    let callee = cache.pin(&3).unwrap();
    assert!(cache.admit(1, 1, COST).is_err());
    drop(caller);
    assert_eq!(cache.admit(1, 1, COST).unwrap(), [0]);
    assert!(cache.accepts(&3, &callee));
    assert_eq!(cache.stats().peak.entries, 3);
    assert_eq!(cache.stats().peak.metadata_bytes, 384);
}

#[test]
fn stale_version_cannot_invalidate_or_resume_replacement() {
    let mut cache = Cache::new(Limits {
        entries: 2,
        executable_bytes: 8192,
        metadata_bytes: 256,
    });
    cache.admit(0, "old", COST).unwrap();
    let lease = cache.pin(&0).unwrap();
    let weak = cache.watchpoint(&0).unwrap();
    assert!(weak.invalidate());
    assert!(cache.pin(&0).is_none());
    cache.remove(&0);
    cache.admit(0, "new", COST).unwrap();
    assert_eq!(cache.stats().resident.entries, 2);
    assert!(!cache.accepts(&0, &lease));
    assert!(!weak.invalidate());
    assert_eq!(cache.get(&0), Some(&"new"));
    assert_eq!(cache.admit(1, "cold", COST).unwrap(), [0]);
    assert_eq!(cache.stats().resident.entries, 2);
    drop(lease);
    assert_eq!(cache.stats().resident.entries, 1);
}

#[test]
fn zero_capacity_and_oversize_do_not_displace_code() {
    let mut zero = Cache::new(Limits { entries: 0, ..ONE });
    assert!(zero.admit(0, 0, Charge::default()).is_err());
    let mut cache = Cache::new(ONE);
    cache.admit(0, 0, COST).unwrap();
    assert!(
        cache
            .admit(
                1,
                1,
                Charge {
                    executable_bytes: 4097,
                    ..COST
                }
            )
            .is_err()
    );
    assert_eq!(cache.get(&0), Some(&0));
    assert_eq!(cache.stats().evictions, 0);
}
