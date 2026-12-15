// SPDX-License-Identifier: BSD-3-Clause
//! A shared memory's bytes are one store behind a lock, whichever agent holds
//! the memory: writes, growth, read-modify-write and waiters are seen by all,
//! and a guard held twice in one thread fails instead of waiting on itself.

use std::sync::Arc;
use std::thread;

use super::{Memory, SharedMemory, Trap};

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn a_handle_crosses_threads_and_a_memory_does_not_need_to() {
    assert_send_sync::<SharedMemory>();
}

#[test]
fn an_ordinary_memory_has_no_handle() {
    let memory = Memory::new(1, Some(2)).expect("memory");
    assert!(!memory.is_shared());
    assert!(memory.shared_handle().is_none());
}

#[test]
fn threads_see_each_others_bytes_size_and_waiters() {
    let memory = Memory::new_shared(1, 3).expect("memory");
    let handle = memory
        .shared_handle()
        .expect("a shared memory has a handle");
    let back = thread::spawn(move || {
        let memory = Memory::from_shared(&handle);
        assert!(memory.write(100, &[1, 2, 3]));
        assert_eq!(memory.grow(1), Some(1));
        memory.shared_handle().expect("handle")
    })
    .join()
    .expect("thread");
    let other = Memory::from_shared(&back);
    // The other agent's writes and growth are ours, and so is the queue.
    assert_eq!(memory.read(100, 3), Some(vec![1, 2, 3]));
    assert_eq!(memory.pages(), 2);
    assert!(memory.same(&other));
    assert!(Arc::ptr_eq(
        memory.waiters.as_ref().expect("waiters"),
        other.waiters.as_ref().expect("waiters"),
    ));
    // The bytes outlive the memory that made them.
    drop(memory);
    assert_eq!(other.read(100, 3), Some(vec![1, 2, 3]));
    assert_eq!(other.maximum(), Some(3));
}

#[test]
fn a_shared_memory_never_grows_past_its_maximum_in_any_thread() {
    let memory = Memory::new_shared(1, 2).expect("memory");
    let handle = memory.shared_handle().expect("handle");
    let grown = thread::spawn(move || Memory::from_shared(&handle).grow(1))
        .join()
        .expect("thread");
    assert_eq!(grown, Some(1));
    assert_eq!(memory.grow(1), None);
    assert_eq!(memory.pages(), 2);
}

#[test]
fn read_modify_write_is_one_step_across_threads() {
    let memory = Memory::new_shared(1, 1).expect("memory");
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let handle = memory.shared_handle().expect("handle");
            thread::spawn(move || {
                let memory = Memory::from_shared(&handle);
                for _ in 0..5000 {
                    memory
                        .read_modify_write(8, 4, |old| Some(old.wrapping_add(1)))
                        .expect("in bounds");
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().expect("thread");
    }
    let bytes = memory.read(8, 4).expect("bytes");
    assert_eq!(u32::from_le_bytes(bytes.try_into().expect("four")), 20_000);
}

#[test]
fn a_compare_exchange_changes_the_bytes_only_when_they_match() {
    let memory = Memory::new_shared(1, 1).expect("memory");
    assert!(memory.write(0, &[5, 0, 0, 0, 0, 0, 0, 0]));
    let swap = |expected: u64, new: u64| {
        memory
            .read_modify_write(0, 8, |old| (old == expected).then_some(new))
            .expect("in bounds")
    };
    assert_eq!(swap(4, 9), Some(5));
    assert_eq!(memory.read(0, 1), Some(vec![5]));
    assert_eq!(swap(5, 9), Some(5));
    assert_eq!(memory.read(0, 1), Some(vec![9]));
    assert_eq!(
        memory.read_modify_write(65_532, 8, Some),
        Err(Trap::OutOfBoundsMemory)
    );
}

#[test]
fn a_second_guard_in_one_thread_fails_and_does_not_wait() {
    let memory = Memory::new_shared(1, 1).expect("memory");
    let held = memory.borrow_bytes_mut().expect("the first guard");
    assert!(memory.borrow_bytes().is_none());
    assert!(memory.borrow_bytes_mut().is_none());
    assert_eq!(memory.len(), 0);
    assert!(!memory.write(0, &[1]));
    assert_eq!(memory.lock().err(), Some(Trap::Inconsistent));
    drop(held);
    assert_eq!(memory.len(), 65_536);
    assert!(memory.write(0, &[1]));
}

#[test]
fn another_thread_waits_for_a_guard_and_then_gets_it() {
    let memory = Memory::new_shared(1, 1).expect("memory");
    let handle = memory.shared_handle().expect("handle");
    let mut held = memory.borrow_bytes_mut().expect("guard");
    held[0] = 7;
    let waiter = thread::spawn(move || {
        let memory = Memory::from_shared(&handle);
        // Blocks until the main thread lets go, then sees what it wrote.
        memory.read(0, 1)
    });
    thread::sleep(std::time::Duration::from_millis(30));
    held[1] = 8;
    drop(held);
    let seen = waiter.join().expect("thread").expect("bytes");
    assert_eq!(seen, vec![7]);
    assert_eq!(memory.read(1, 1), Some(vec![8]));
}

#[test]
fn a_run_of_bytes_can_be_narrowed_inside_the_guard() {
    let memory = Memory::new_shared(1, 1).expect("memory");
    assert!(memory.write(10, &[1, 2, 3, 4]));
    let bytes = memory.borrow_bytes().expect("bytes");
    let part = bytes.narrow(10..14).expect("inside");
    assert_eq!(&*part, &[1, 2, 3, 4]);
    let inner = part.narrow(1..3).expect("inside");
    assert_eq!(&*inner, &[2, 3]);
    assert!(inner.narrow(0..3).is_none());
}
