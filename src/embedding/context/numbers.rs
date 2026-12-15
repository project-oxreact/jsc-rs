// SPDX-License-Identifier: BSD-3-Clause
//! A numeric immediate has an immutable representation and remains issued
//! for the lifetime of its group (only cells are swept). A hit must match
//! the issuing context *and* a word actually registered there. Never infer
//! validity from the NaN-box tag. The cache owns no VM values or contexts.
use super::*;
use std::cell::RefCell;
use std::sync::Weak;

const SLOTS: usize = 256;
struct Recent {
    id: usize,
    active: Arc<AtomicUsize>,
    context: Weak<OpaqueJSContext>,
    words: [usize; SLOTS],
}
thread_local! {
    static RECENT: RefCell<Option<Recent>>=const{RefCell::new(None)};
}
fn index(word: usize) -> usize {
    word.wrapping_mul(0x9e3779b97f4a7c15) >> (usize::BITS - SLOTS.ilog2())
}

impl OpaqueJSContext {
    pub(super) fn recent(id: usize) -> Option<Arc<Self>> {
        RECENT
            .try_with(|slot| {
                let cache = slot.borrow();
                let r = cache.as_ref()?;
                if r.id != id || r.active.load(Ordering::Acquire) == 0 {
                    return None;
                }
                r.context.upgrade()
            })
            .ok()
            .flatten()
    }
    pub(super) fn remember_context(ctx: &Arc<Self>) {
        let _ = RECENT.try_with(|slot| {
            *slot.borrow_mut() = Some(Recent {
                id: ctx.id,
                active: ctx.active.clone(),
                context: Arc::downgrade(ctx),
                words: [0; SLOTS],
            });
        });
    }
    pub(in crate::embedding) fn issued_number(id: usize, word: usize) -> Option<f64> {
        RECENT
            .try_with(|slot| {
                let cache = slot.borrow();
                let r = cache.as_ref()?;
                if r.id != id
                    || word == 0
                    || r.words[index(word)] != word
                    || r.active.load(Ordering::Acquire) == 0
                {
                    return None;
                }
                ValueBits::from_raw(word as u64).as_number()
            })
            .ok()
            .flatten()
    }
    pub(super) fn remember_number(&self, word: usize) {
        let _ = RECENT.try_with(|slot| {
            if let Some(r) = slot.borrow_mut().as_mut()
                && r.id == self.id
            {
                r.words[index(word)] = word;
            }
        });
    }
    pub(in crate::embedding) fn cached_args(
        &self,
        ids: &[usize],
        dest: &mut [RuntimeValue],
    ) -> bool {
        RECENT
            .try_with(|slot| {
                let cache = slot.borrow();
                let Some(r) = cache.as_ref() else {
                    return false;
                };
                if r.id != self.id || r.active.load(Ordering::Acquire) == 0 {
                    return false;
                }
                for (&word, slot) in ids.iter().zip(dest) {
                    if word == 0 || r.words[index(word)] != word {
                        return false;
                    }
                    *slot = RuntimeValue::Scalar(ValueBits::from_raw(word as u64));
                }
                true
            })
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_tokens_require_issuance_and_an_active_context() {
        let a = OpaqueJSContext::create().unwrap();
        let b = OpaqueJSContext::create().unwrap();
        let owner = OpaqueJSContext::lookup(a).unwrap();
        let word = ValueBits::from_i32(924);
        let raw = word.raw() as usize;
        assert_eq!(OpaqueJSContext::issued_number(a, raw), None);
        assert_eq!(owner.immediate(word), Some(raw));
        assert_eq!(OpaqueJSContext::issued_number(a, raw), Some(924.));
        assert_eq!(OpaqueJSContext::issued_number(b, raw), None);
        assert_eq!(OpaqueJSContext::issued_number(a, raw + 1), None);
        std::thread::spawn(move || OpaqueJSContext::release(a))
            .join()
            .unwrap();
        assert_eq!(OpaqueJSContext::issued_number(a, raw), None);
        assert!(OpaqueJSContext::recent(a).is_none());
        OpaqueJSContext::release(b);
    }
}
