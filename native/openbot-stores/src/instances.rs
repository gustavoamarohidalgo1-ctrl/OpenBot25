use crate::failure::{Failure, Outcome};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub struct Instances<T> {
    items: Mutex<Option<HashMap<u64, Arc<Mutex<T>>>>>,
    next: AtomicU64,
}

impl<T> Instances<T> {
    pub const fn new() -> Instances<T> {
        Instances { items: Mutex::new(None), next: AtomicU64::new(1) }
    }

    fn items(&self) -> MutexGuard<'_, Option<HashMap<u64, Arc<Mutex<T>>>>> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn create(&self, state: T) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.items().get_or_insert_with(HashMap::new).insert(id, Arc::new(Mutex::new(state)));
        id
    }

    pub fn remove(&self, id: u64) {
        if let Some(items) = self.items().as_mut() {
            items.remove(&id);
        }
    }

    pub fn with<R>(&self, id: i64, work: impl FnOnce(&mut T) -> Outcome<R>) -> Outcome<R> {
        let found = u64::try_from(id).ok().and_then(|id| self.items().as_ref()?.get(&id).cloned());
        let state = found.ok_or_else(|| Failure::message("The store instance is closed."))?;
        let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
        work(&mut state)
    }
}
