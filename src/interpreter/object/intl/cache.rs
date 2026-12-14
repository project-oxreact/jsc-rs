// SPDX-License-Identifier: BSD-3-Clause
//! Bounded, realm-owned LRU for immutable service settings. VM frames have
//! already observed all options before calling resolve. Only normalized,
//! validated keys enter here. No JS values, bound functions or inputs.
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

const CAPACITY: usize = 8;
struct Entry<K, V> {
    global: usize,
    key: K,
    value: Rc<V>,
}

pub(super) struct Cache<K, V>(RefCell<VecDeque<Entry<K, V>>>);

impl<K, V> Default for Cache<K, V> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

impl<K: Eq, V> Cache<K, V> {
    pub(super) fn resolve<E>(
        &self,
        global: usize,
        key: K,
        create: impl FnOnce(&K) -> Result<V, E>,
    ) -> Result<Rc<V>, E> {
        {
            let mut entries = self.0.borrow_mut();
            if let Some(i) = entries
                .iter()
                .position(|entry| entry.global == global && entry.key == key)
            {
                let entry = entries.remove(i).unwrap();
                let value = entry.value.clone();
                entries.push_front(entry);
                return Ok(value);
            }
        }
        // Drop the table borrow before allocating or reporting any error.
        let value = Rc::new(create(&key)?);
        let mut entries = self.0.borrow_mut();
        entries.truncate(CAPACITY - 1);
        entries.push_front(Entry {
            global,
            key,
            value: value.clone(),
        });
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{R, Realm, Runtime, Site, Word};
    use super::*;

    #[test]
    fn bounded_eviction_reentry_failure_and_realm_drop() {
        let cache = Cache::default();
        let get = |global, key| cache.resolve(global, key, |k| Ok::<_, ()>(*k)).unwrap();
        let first = get(0, 1usize);
        assert!(Rc::ptr_eq(&first, &get(0, 1)));
        assert!(!Rc::ptr_eq(&first, &get(1, 1)));
        let witness = Rc::downgrade(&first);
        drop(first);
        for i in 2..=1024 {
            get(0, i);
        }
        assert!(witness.upgrade().is_none());
        assert_eq!(cache.0.borrow().len(), CAPACITY);
        let last = Rc::downgrade(&get(0, 1024));
        assert!(
            cache
                .resolve(0, 0, |_| {
                    get(0, 1024);
                    Err(())
                })
                .is_err()
        );
        assert!(last.upgrade().is_some());
        println!(
            "cache requests 1024, entries {}, allocated slots {}",
            cache.0.borrow().len(),
            cache.0.borrow().capacity()
        );
        drop(cache);
        assert!(last.upgrade().is_none());
    }

    #[test]
    fn actual_service_settings_are_realm_local_and_drop_with_realm() {
        let make = |realm: &Rc<Realm>, fraction: u8, display: &str| {
            let runtime = Runtime::new(realm);
            let locales = runtime.array(vec![R::text("ar-EG")]).unwrap();
            let mut args = vec![locales, Word::UNDEFINED.into(), R::text("short")];
            for _ in 0..10 {
                args.extend([R::text("short"), R::text(display)]);
            }
            args.push(Word::from_i32(fraction.into()).into());
            runtime
                .duration_formatter(
                    &args,
                    Site {
                        offset: 0,
                        text: &[],
                    },
                )
                .unwrap()
        };
        let a = Rc::new(Realm::default());
        let b = Rc::new(Realm::default());
        let first = make(&a, 3, "auto");
        assert!(Rc::ptr_eq(&first, &make(&a, 3, "auto")));
        assert!(!Rc::ptr_eq(&first, &make(&a, 4, "auto")));
        assert!(!Rc::ptr_eq(&first, &make(&a, 3, "always")));
        assert!(!Rc::ptr_eq(&first, &make(&b, 3, "auto")));
        let witness = Rc::downgrade(&first);
        drop(first);
        a.collect().unwrap();
        assert!(witness.upgrade().is_some());
        drop(a);
        assert!(witness.upgrade().is_none());
    }

    #[test]
    fn relative_slots_release_receivers_and_evict_icu_state() {
        let realm = Rc::new(Realm::default());
        let runtime = Runtime::new(&realm);
        let site = Site {
            offset: 0,
            text: &[],
        };
        let parent = realm.create(None).unwrap();
        let make = |locale: &str| {
            let locales = runtime.array(vec![R::text(locale)]).unwrap();
            let args = [
                Word::UNDEFINED.into(),
                parent.clone(),
                locales,
                Word::UNDEFINED.into(),
                R::text("long"),
                R::text("auto"),
            ];
            runtime
                .intl_relative_time_format("create", &args, site)
                .unwrap()
        };
        let collect = || {
            realm.space.vm().collect().unwrap();
            realm.prune();
        };
        let first = make("en");
        let first_id = first.object().unwrap().identity();
        let slots = &realm.locales.relatives;
        let witness = Rc::downgrade(&slots.borrow()[&first_id]);
        let mut burst = Vec::new();
        for _ in 0..256 {
            burst.push(make("en"))
        }
        assert_eq!(witness.strong_count(), 258); // 257 receivers plus cache
        let peak = slots.borrow().capacity();
        drop(burst);
        collect();
        assert_eq!(slots.borrow().len(), 1);
        assert!(slots.borrow().capacity() < peak / 4);
        println!(
            "relative slots 257 -> 1, buckets {peak} -> {}",
            slots.borrow().capacity()
        );
        for locale in ["fr", "de", "es", "ja", "ru", "ar", "it", "ko", "pl"] {
            drop(make(locale))
        }
        collect();
        assert_eq!(witness.strong_count(), 1);
        assert_eq!(realm.locales.relative_cache.0.borrow().len(), CAPACITY);
        drop(first);
        collect();
        assert!(witness.upgrade().is_none());
        assert!(slots.borrow().is_empty());
        let current = Rc::downgrade(&realm.locales.relative_cache.0.borrow()[0].value);
        drop(parent);
        drop(runtime);
        drop(realm);
        assert!(current.upgrade().is_none());
    }
}
